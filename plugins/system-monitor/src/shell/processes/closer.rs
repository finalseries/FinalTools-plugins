//! One process looked at closer: all that is known of it, or why something is not (SM-REQ-420). The fields are one stop of
//! the keyboard; from there each can be come to, read and copied.

use std::cell::RefCell;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::accesskit::Action;
use gpui::prelude::*;
use gpui::{
    div, px, relative, rems, AnyElement, Bounds, Context, FontWeight, HighlightStyle, KeyDownEvent,
    MouseButton, Pixels, Role, ScrollHandle, SharedString, StyledText, Window,
};

use super::super::controls::Region;
use super::super::icons;
use super::super::performance::curves::{small, Look};
use super::super::values::{named_quietly, spoken};
use super::super::view::words_of;
use super::super::{scroll_by, Down, End, Home, PageDown, PageUp, Shell, Up};
use super::{name_of_process, time_of};
use crate::metrics::outside::{mark, Outside};
use crate::performance::series::{Point, Series, Why};
use crate::processes::field::{card_name, cell, percent, Cell, Field, Part, State, ALL};
use crate::processes::table::Of;
use crate::processes::{Entry, Found, Snapshot};
use crate::services::Key;
use crate::source::{Lack, Read, Shown};
use crate::theme::{color, display};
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
    /// How much of the processor it had since it is looked at.
    lately: Series,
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
            lately: Series::new(Instant::now()),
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
                let point = match self.of.of.processor {
                    Shown::Value(share) => Ok(share),
                    Shown::Unavailable(lack) => Err(Why::Lack(lack)),
                    Shown::Reading => Err(Why::Reading),
                };
                self.note(snapshot.read, point);
            }
            Found::Gone => self.fate = Fate::Ended(snapshot.clock),
            Found::Unsure(_) => {
                // Each time, so that what comes after it does not stand for all of that.
                self.note(snapshot.read, Err(Why::Lack(Lack::Unknown)));
                if self.fate == Fate::Here {
                    self.of = Arc::new(self.of.without_now(Some(Lack::Unknown)));
                    self.fate = Fate::Unsure(snapshot.clock);
                }
            }
        }
    }

    fn note(&mut self, read: Read, point: Point) {
        if self.lately.last().is_none_or(|last| read.at > last) {
            self.lately.push(read, vec![point], 0);
        }
    }

    /// Nothing is known of any process, because of `lack` or since it is still to come.
    pub fn wait(&mut self, lack: Option<Lack>, last: Option<Read>, now: Instant) {
        // What comes after it does not stand for the time until then.
        if let (Some(lack), Some(last), false) = (lack, last, self.has_ended()) {
            // Of an answer that does not come there is no reading of its own: it is missing up to now.
            let is_new = self.lately.last().is_none_or(|known| last.at > known);
            let at = if is_new { last.at } else { now };
            self.note(Read { at, ..last }, Err(Why::Lack(lack)));
        }
        self.of = Arc::new(self.of.without_now(lack));
    }

    pub fn has_ended(&self) -> bool {
        matches!(self.fate, Fate::Ended(_))
    }

    pub fn cell(&self, field: Field, cards: usize) -> Cell {
        cell(&self.of, field, cards, self.has_ended())
    }

    /// Where the field the keyboard is at is in the window.
    pub fn place(&self) -> Option<Bounds<Pixels>> {
        place_in(self.at, &self.scroll)
    }

    /// What is known of it, and of each card where there are several.
    pub fn fields(cards: usize) -> impl Iterator<Item = Field> {
        ALL.into_iter().filter(move |field| match field {
            Field::OfCard(n) => cards > 1 && usize::from(*n) < cards,
            _ => true,
        })
    }

    pub fn field(&self, cards: usize) -> Field {
        Closer::fields(cards).nth(self.at).unwrap_or(Field::Name)
    }
}

/// How high all that is known of one thing is at least.
pub const ROOM: f32 = 9.;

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
    count: |this| Closer::fields(this.cards()).count(),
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
    fn cards(&self) -> usize {
        let snapshot = self.processes.table.snapshot();
        snapshot.map_or(0, |s| s.cards.len())
    }

    pub(super) fn closer_cell(&self) -> Option<(Field, Cell)> {
        let closer = self.processes.closer.as_ref()?;
        let field = closer.field(self.cards());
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
        let created = cell(&closer.of, Field::Created, 0, false);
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
        let (said, file) = closer.of.title();
        let pid = words::NUMBER_IS.with(&[&closer.of.id().pid.to_string()]);
        let title = div()
            .id("closer-title")
            .role(Role::Heading)
            .aria_level(1)
            .aria_label(format!("{}{}{}", name, words::AND.text(), spoken(&created)))
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                self.in_full(&vec![Part::Outside(said.clone())])
                    .font(display())
                    .text_base()
                    .line_height(relative(1.3))
                    .font_weight(FontWeight::BOLD),
            )
            .child(
                self.in_full(&vec![
                    Part::Outside(file.unwrap_or(said).clone()),
                    Part::Own(pid),
                ])
                .text_xs()
                .text_color(color(colors.faint)),
            );
        let close = self.tool(
            "closer-close",
            words::CLOSE.text(),
            icons::close,
            false,
            cx,
            |this, window, cx| this.close_closer(window, cx),
        );
        let head = div()
            .flex_none()
            .flex()
            .items_start()
            .gap(rems(0.7))
            .child(self.face(&closer.of, 2.75, colors))
            .child(title)
            .child(close);
        Some(
            self.ground()
                .id("closer")
                .role(Role::Group)
                .aria_label(words::DETAILS.text())
                .flex_1()
                .p(rems(0.875))
                .flex()
                .flex_col()
                .gap(rems(0.625))
                .child(head)
                .children(fate)
                .children(self.lately_view(closer))
                .children(self.of_each_card(closer))
                .children(self.fields_view(window, cx))
                .child(self.closer_buttons(cx))
                .children(self.services_view(window, cx))
                .into_any_element(),
        )
    }

    /// How much of the processor it had since it is looked at. All of it is said among the fields.
    fn lately_view(&self, closer: &Closer) -> Option<impl IntoElement> {
        const RANGE: Duration = Duration::from_secs(60);
        let colors = self.colors();
        let at = closer.lately.last()?;
        let curve = closer.lately.stretches(0, RANGE, at, None);
        let most = curve.iter().filter_map(|s| s.what.ok());
        let most = most.fold(0.05, |most: f64, v| most.max(v.value * 1.15));
        let now = closer.cell(Field::Processor, self.cards());
        let shade = color(colors.of.processor);
        let look = Look {
            shade,
            is_filled: !colors.contrast,
            gap: None,
        };
        let curve = small(curve, RANGE, at, most, look);
        Some(
            div()
                .flex_none()
                .rounded(rems(0.6))
                .overflow_hidden()
                .map(|d| match colors.contrast {
                    true => d.border_1().border_color(color(colors.line)),
                    false => d.bg(color(colors.hover)),
                })
                .child(
                    div()
                        .px(rems(0.7))
                        .pt(rems(0.45))
                        .flex()
                        .justify_between()
                        .text_xs()
                        .child(
                            div()
                                .text_color(color(colors.faint))
                                .child(words::PROCESSOR.text()),
                        )
                        .child(self.in_full(&now).font_weight(FontWeight::SEMIBOLD)),
                )
                .child(div().h(rems(2.6)).child(curve)),
        )
    }

    /// What it uses of each card, where there are several.
    fn of_each_card(&self, closer: &Closer) -> Option<impl IntoElement> {
        let colors = self.colors();
        let snapshot = self.processes.table.snapshot()?;
        if snapshot.cards.len() < 2 || closer.has_ended() {
            return None;
        }
        let shade = color(colors.of.card);
        let lines = snapshot.cards.iter().zip(&closer.of.had).enumerate();
        let lines = lines.map(|(n, (card, had))| {
            let kind = card.is_separate.map(|is| match is {
                true => words::CARD_SEPARATE.text(),
                false => words::CARD_BUILT_IN.text(),
            });
            let share = had.usage.map(|(share, _)| share);
            let part = share.value().unwrap_or(0.).clamp(0., 1.) as f32;
            let value = match share {
                Shown::Value(share) => percent(share),
                Shown::Reading => State::Reading.text(),
                Shown::Unavailable(lack) => State::Unavailable(lack).text(),
            };
            div()
                .flex()
                .items_center()
                .gap(rems(0.5))
                .text_xs()
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .gap(rems(0.25))
                        .text_color(color(colors.faint))
                        .child(card_name(n))
                        .children(kind),
                )
                .child(
                    div()
                        .flex_1()
                        .h(px(4.))
                        .rounded_full()
                        .bg(shade.opacity(0.18))
                        .children((part > 0.).then(|| {
                            let full = div().h_full().rounded_full().bg(shade);
                            full.w(relative(part)).min_w(px(3.))
                        })),
                )
                .child(
                    div()
                        .flex_none()
                        .min_w(rems(2.6))
                        .flex()
                        .justify_end()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(value),
                )
        });
        let lines: Vec<_> = lines.collect();
        Some(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(rems(0.35))
                .children(lines),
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
        let mut ends = Vec::new();
        let command = of.as_ref().map(|of| of.text(|d| &d.command));
        match command.and_then(|of| lacking(of, has_ended)) {
            None => buttons.push(self.tool(
                "closer-command",
                words::COPY_COMMAND.text(),
                icons::command,
                false,
                cx,
                |this, window, cx| this.ask_or_copy_command(window, cx),
            )),
            Some(why) => reasons.push(words::COPY_COMMAND_NOT.with(&[&why])),
        }
        let path = of.as_ref().map(|of| of.text(|d| &d.path));
        match path.and_then(|of| lacking(of, has_ended)) {
            None => buttons.push(self.tool(
                "closer-place",
                words::OPEN_PLACE.text(),
                icons::folder,
                false,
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
            Some(_) => buttons.push(self.tool(
                "closer-parent",
                words::GO_TO_PARENT.text(),
                icons::above,
                false,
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
            ends = self.end_buttons("closer", &of, has_ended, cx);
        }
        buttons.push(self.tool(
            "closer-copy",
            words::COPY_FIELD.text(),
            icons::copy,
            false,
            cx,
            |this, _, cx| this.copy_field(cx),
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
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(rems(0.15))
                    .children(ends)
                    .children(buttons),
            )
            .children(reasons)
    }

    fn fields_view(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let closer = self.processes.closer.as_ref()?;
        let fields = Closer::fields(self.cards()).map(|field| OneField {
            key: field.key().into(),
            name: field.name().text(),
            what: match matches!(field, Field::Description | Field::Company | Field::Version) {
                true => Some(words::CLAIMED),
                false => field.what(),
            },
            value: closer.cell(field, self.cards()),
            is_long: field == Field::Command,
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
        // That nobody has verified it is always to be seen; what a number is, where the pointer is.
        let claimed = what.filter(|what| *what == words::CLAIMED);
        let tip = what.filter(|_| claimed.is_none());
        let tip = tip.map(|what| self.tip(move || div().child(what.text()).into_any_element()));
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
            .px(rems(0.2))
            .py(rems(0.12))
            .border_2()
            .rounded(rems(0.35))
            .border_color(match is_focused {
                true => color(colors.focus),
                false => gpui::transparent_black(),
            })
            .when_some(tip, |d, tip| d.tooltip(tip))
            .flex()
            .flex_wrap()
            .gap_x(rems(0.6))
            .child(
                div()
                    .flex_none()
                    .w(rems(4.6))
                    .text_color(color(colors.faint))
                    .child(name),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(rems(7.))
                    .child(shown)
                    .children(claimed.map(|what| {
                        div()
                            .text_xs()
                            .text_color(color(colors.faint))
                            .child(what.text())
                    })),
            )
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::processes::tests::{entry, snapshot};

    /// What was not known meanwhile stays a gap, and is no part of what was read after it.
    #[test]
    fn what_was_not_known_is_a_gap_in_its_curve() {
        let start = Instant::now();
        let at = |n: u64| start + Duration::from_secs(n);
        let read = |n| Read {
            at: at(n),
            slept: 0,
            gap: Duration::from_secs(15),
        };
        let seen = |n, is_sure: bool| {
            let mut of = entry(7, "a.exe", 0);
            if !is_sure {
                of.of.id.created = None;
            }
            let mut all = snapshot(vec![of]);
            let own = Arc::get_mut(&mut all).unwrap();
            (own.at, own.read) = (at(n), read(n));
            all
        };
        let known = |closer: &Closer, n| {
            let all = closer
                .lately
                .stretches(0, Duration::from_secs(60), at(n), None);
            let of = all.iter().filter(|s| s.what.is_ok());
            of.map(|s| (s.from, s.to)).collect::<Vec<_>>()
        };
        let mut closer = Closer::new(Arc::new(entry(7, "a.exe", 0)));
        for n in 1..=2 {
            closer.follow(&seen(n, true));
        }
        for n in 3..=5 {
            closer.follow(&seen(n, false));
        }
        closer.follow(&seen(6, true));
        let last = known(&closer, 6).pop();
        assert_eq!(last, Some((at(5), at(6))), "not sure of it");

        // Refused, and then no answer at all.
        let denied = Some(Lack::Denied);
        closer.wait(denied, Some(read(7)), at(7));
        for n in 8..=10 {
            closer.wait(Some(Lack::NoAnswer), Some(read(7)), at(n));
        }
        closer.follow(&seen(11, true));
        let last = known(&closer, 11).pop();
        assert_eq!(last, Some((at(10), at(11))), "not read");
    }
}

//! What can be pressed: each has a name by which the keyboard finds it again from one frame to the next, a ring round it
//! while the keyboard is at it, and its place, so that it can be scrolled into sight.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::accesskit::Action;
use gpui::prelude::*;
use gpui::{
    canvas, div, rems, App, Bounds, Context, Div, FocusHandle, FontWeight, Pixels, Role,
    ScrollHandle, SharedString, Stateful, Window,
};

use super::{Armed, Shell};
use crate::theme::{color, Palette};

/// The button of a question that changes nothing.
pub const CANCEL: &str = "cancel";
pub const CONFIRM: &str = "confirm";
/// What is told at the top.
pub const NOTICES: &str = "notices";

/// The part of the window a control is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Notices,
    Page,
    Question,
    /// What is chosen from in a question, above its answers.
    Choices,
}

struct Seen {
    name: SharedString,
    region: Option<Region>,
    /// None for a part that is scrolled as a whole.
    place: Option<Rc<Cell<Bounds<Pixels>>>>,
}

#[derive(Default)]
pub struct Controls {
    handles: HashMap<SharedString, FocusHandle>,
    /// Those of the frame that is made now, in order, and of the one before.
    now: Vec<Seen>,
    before: Vec<Seen>,
    /// What the keyboard was at in the last frame.
    at: Option<SharedString>,
    /// A screen reader moved the keyboard there.
    read: bool,
}

impl Controls {
    pub fn handle(&mut self, name: impl Into<SharedString>, cx: &mut App) -> FocusHandle {
        let of = self.handles.entry(name.into());
        of.or_insert_with(|| cx.focus_handle()).clone()
    }

    pub fn focused(&self, window: &Window) -> Option<SharedString> {
        let is = |h: &FocusHandle| h.is_focused(window);
        self.handles
            .iter()
            .find(|(_, h)| is(h))
            .map(|(name, _)| name.clone())
    }

    /// The part of the window the keyboard is in.
    pub fn region(&self, window: &Window) -> Option<Region> {
        let at = self.focused(window)?;
        self.now.iter().find(|s| s.name == at)?.region
    }

    /// The handle of a part that the keyboard comes to so that it can be scrolled. `place` is that of what is to be brought
    /// into sight then, if anything is.
    pub fn part(
        &mut self,
        name: &'static str,
        region: Region,
        place: Option<Rc<Cell<Bounds<Pixels>>>>,
        cx: &mut App,
    ) -> FocusHandle {
        self.now.push(Seen {
            name: name.into(),
            region: Some(region),
            place,
        });
        self.handle(name, cx)
    }

    pub fn begin(&mut self) {
        self.before = std::mem::take(&mut self.now);
    }

    pub fn count(&self) -> usize {
        self.now.len()
    }

    /// The page they were for was not made after all.
    pub fn forget_after(&mut self, count: usize) {
        self.now.truncate(count);
    }

    #[cfg(test)]
    pub fn names(&self) -> Vec<SharedString> {
        self.now.iter().map(|s| s.name.clone()).collect()
    }

    #[cfg(test)]
    pub fn place_of(&self, name: &str) -> Bounds<Pixels> {
        let seen = self.now.iter().find(|s| s.name == name);
        seen.unwrap().place.as_ref().unwrap().get()
    }

    /// What the keyboard is to go to, when what it was at is not there any more: the nearest that is. A screen
    /// reader can bring it to what is behind a question, too: from there it goes back to where it was.
    pub fn instead(
        &self,
        focused: Option<&SharedString>,
        is_reached: impl Fn(Option<Region>) -> bool,
    ) -> Option<SharedString> {
        let at = focused.and_then(|f| self.now.iter().find(|s| s.name == *f));
        if let Some(at) = at {
            if is_reached(at.region) {
                return None;
            }
            let mut reached = self.now.iter().filter(|s| is_reached(s.region));
            let before = reached.clone().find(|s| Some(&s.name) == self.at.as_ref());
            return before.or(reached.next()).map(|s| s.name.clone());
        }
        let was = focused.or(self.at.as_ref());
        let at = was
            .and_then(|w| self.before.iter().position(|s| s.name == *w))
            .unwrap_or(0);
        let after = self.before.iter().skip(at);
        let earlier = self.before.iter().take(at).rev();
        let mut reached = self.now.iter().filter(|s| is_reached(s.region));
        let near = after
            .chain(earlier)
            .find(|s| reached.clone().any(|n| n.name == s.name));
        near.or(reached.next()).map(|s| s.name.clone())
    }

    /// Where the control the keyboard has just come to was drawn.
    pub fn arrived(&mut self, window: &Window) -> Option<(Region, Bounds<Pixels>)> {
        let at = self.focused(window);
        if at == self.at {
            return None;
        }
        self.at = at;
        let seen = self
            .now
            .iter()
            .find(|s| Some(&s.name) == self.at.as_ref())?;
        Some((seen.region?, seen.place.as_ref()?.get()))
    }
}

/// How a control looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Button,
    /// The one of several that is meant to be pressed.
    Main,
    /// One that ends something, or does what cannot be taken back.
    Ends,
    /// The same where another is the one that is meant.
    Warns,
    /// One of the pages, or of the choices of a setting, and whether it is the one.
    Tab(bool),
    Choice(bool),
}

impl Shell {
    /// Those behind a question are not reached by the keyboard, or a screen reader, while there is one.
    pub(super) fn is_reached(&self, region: Option<Region>) -> bool {
        self.asking.is_none() || matches!(region, Some(Region::Question | Region::Choices))
    }

    /// What is put into it can be pressed, with a pointer, the keyboard or a screen reader.
    pub(super) fn pressable(
        &self,
        name: SharedString,
        role: Role,
        label: SharedString,
        region: Option<Region>,
        cx: &mut Context<Self>,
        does: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) -> Stateful<Div> {
        let does = Rc::new(does);
        let read = does.clone();
        let colors = self.colors();
        let place = Rc::new(Cell::default());
        let handle = {
            let mut controls = self.controls.borrow_mut();
            let place = place.clone();
            controls.now.push(Seen {
                name: name.clone(),
                region,
                place: Some(place),
            });
            controls.handle(name.clone(), cx)
        };
        let reached = self.is_reached(region);
        let is_answer = name == CONFIRM;
        let to = handle.clone();
        let pressed = cx.listener(move |this, _: &(), window, cx| {
            if reached {
                if is_answer {
                    this.arm(Armed::at_once);
                }
                read(this, window, cx);
            }
        });
        let come_to = cx.listener(move |this, _: &(), window, cx| {
            if reached {
                this.controls.get_mut().read = true;
                window.focus(&to, cx);
                cx.notify();
            }
        });
        let mark = canvas(move |bounds, _, _| place.set(bounds), |_, _, _, _| ());
        div()
            .id(name)
            .role(role)
            .aria_label(label)
            .track_focus(&handle.tab_stop(reached))
            .relative()
            .max_w_full()
            // Outside the control, so that it stands out from what is behind all of them.
            .p(rems(0.06))
            .rounded(rems(0.7))
            .border_2()
            .border_color(gpui::transparent_black())
            // Whoever uses the pointer knows where it is.
            .focus_visible(|d| d.border_color(color(colors.focus)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| does(this, window, cx)))
            // Without these GPUI presses with the pointer where the control is, and one that is scrolled out of sight
            // would press another, or nothing.
            .on_a11y_action(Action::Click, move |_, window, cx| pressed(&(), window, cx))
            .on_a11y_action(Action::Focus, move |_, window, cx| come_to(&(), window, cx))
            .child(mark.absolute().inset_0())
    }

    pub(super) fn control(
        &self,
        name: impl Into<SharedString>,
        label: SharedString,
        kind: Kind,
        region: Option<Region>,
        cx: &mut Context<Self>,
        does: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) -> Stateful<Div> {
        let role = match kind {
            Kind::Button | Kind::Main | Kind::Ends | Kind::Warns => Role::Button,
            Kind::Tab(_) => Role::Tab,
            Kind::Choice(_) => Role::RadioButton,
        };
        self.pressable(name.into(), role, label.clone(), region, cx, does)
            .child(faced(label, kind, self.colors()))
            .when_some(as_chosen(kind), |d, chosen| match kind {
                Kind::Tab(_) => d.aria_selected(chosen),
                _ => d.aria_toggled(chosen.into()),
            })
    }

    pub(super) fn button(
        &self,
        name: impl Into<SharedString>,
        label: SharedString,
        region: Region,
        cx: &mut Context<Self>,
        does: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) -> Stateful<Div> {
        self.control(name, label, Kind::Button, Some(region), cx, does)
    }

    /// Scrolls what the keyboard has just come to into sight. Not under the pointer: a press would miss.
    pub(super) fn reveal(&mut self, window: &Window, cx: &mut Context<Self>) {
        let is_long = self.notices_scroll.max_offset().y > gpui::px(0.);
        if std::mem::replace(&mut self.notices_are_long, is_long) != is_long {
            cx.notify();
        }
        // Whatever comes of it, it is of this time only.
        let read = std::mem::take(&mut self.controls.get_mut().read);
        let Some((region, at)) = self.controls.get_mut().arrived(window) else {
            return;
        };
        if !read && !window.last_input_was_keyboard() {
            return;
        }
        if let Some(handle) = self.scrolled(region) {
            self.bring_into_sight(handle, at, window, cx);
        }
    }

    fn bring_into_sight(
        &self,
        handle: &ScrollHandle,
        at: Bounds<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let view = handle.bounds();
        let room = window.rem_size() / 2.;
        let mut offset = handle.offset();
        if at.top() < view.top() + room {
            offset.y += view.top() + room - at.top();
        } else if at.bottom() > view.bottom() - room {
            // Of what is larger than there is room for, the beginning.
            let most = at.top() - view.top() - room;
            offset.y -= (at.bottom() - view.bottom() + room).min(most);
        } else {
            return;
        }
        offset.y = offset.y.clamp(-handle.max_offset().y, gpui::px(0.));
        handle.set_offset(offset);
        cx.notify();
    }
}

/// What is to be seen of one, within the ring.
pub fn faced(label: SharedString, kind: Kind, colors: Palette) -> Div {
    let is_one = matches!(kind, Kind::Tab(true) | Kind::Choice(true));
    let clear = gpui::transparent_black();
    let (behind, text) = match kind {
        // In a contrast theme what is chosen has its own colours, and no other shade says it.
        _ if is_one && colors.contrast => (color(colors.chosen), colors.on_chosen),
        _ if is_one => (color(colors.raised), colors.text),
        Kind::Tab(_) | Kind::Choice(_) => (clear, colors.text),
        Kind::Button => (color(colors.fill), colors.text),
        Kind::Main => (color(colors.chosen), colors.on_chosen),
        Kind::Warns => (color(colors.fill), colors.danger),
        Kind::Ends if colors.contrast => (color(colors.ends), colors.danger),
        Kind::Ends => (color(colors.ends), 0xffffff),
    };
    let edge = match colors.contrast {
        true => color(colors.edge),
        false => clear,
    };
    div()
        .flex()
        .items_center()
        .gap_2()
        .px(rems(0.75))
        .py(rems(0.22))
        .rounded(rems(0.5))
        .border_1()
        .border_color(edge)
        .bg(behind)
        .text_color(color(text))
        .when(matches!(kind, Kind::Ends | Kind::Main), |d| {
            d.font_weight(FontWeight::SEMIBOLD)
                .hover(|d| d.opacity(0.88))
        })
        .when(!is_one && !matches!(kind, Kind::Ends | Kind::Main), |d| {
            d.hover(|d| d.bg(color(colors.fill_hover)))
        })
        .when(kind == Kind::Warns, |d| d.font_weight(FontWeight::SEMIBOLD))
        // Which one it is does not hang on the shade alone.
        .when(is_one, |d| {
            d.font_weight(FontWeight::SEMIBOLD)
                .when(!colors.contrast, |d| d.shadow_sm())
        })
        .child(div().min_w_0().child(label))
}

/// The mark of the one of several, where they are one below the other.
pub fn round(is_chosen: bool, colors: Palette) -> Div {
    let round = div().size(rems(1.)).flex_none().rounded_full();
    let round = round.flex().items_center().justify_center().border_1();
    match is_chosen {
        true => round
            .border_color(color(colors.chosen))
            .bg(color(colors.chosen))
            .child(
                div()
                    .size(rems(0.38))
                    .rounded_full()
                    .bg(color(colors.on_chosen)),
            ),
        false => round.border_color(color(colors.edge)),
    }
}

/// What is on or off, as a switch.
pub fn switch(is_on: bool, colors: Palette) -> Div {
    let knob = div().size(rems(1.1)).rounded_full();
    div()
        .flex_none()
        .w(rems(2.3))
        .h(rems(1.4))
        .p(rems(0.15))
        .flex()
        .items_center()
        .rounded_full()
        .when(is_on, |d| d.justify_end())
        .map(|d| match (is_on, colors.contrast) {
            (true, _) => d.bg(color(colors.chosen)),
            (false, false) => d.bg(color(colors.edge).opacity(0.45)),
            (false, true) => d.border_1().border_color(color(colors.edge)),
        })
        .child(match (is_on, colors.contrast) {
            (true, true) => knob.bg(color(colors.on_chosen)),
            (false, true) => knob.bg(color(colors.edge)),
            _ => knob.bg(gpui::white()).shadow_sm(),
        })
}

/// Behind several of which one is chosen, so that they are seen to belong together.
pub fn together(colors: Palette) -> Div {
    div()
        .flex()
        .flex_wrap()
        .max_w_full()
        .rounded(rems(0.7))
        .when(!colors.contrast, |d| d.bg(color(colors.fill)))
}

pub fn as_chosen(kind: Kind) -> Option<bool> {
    match kind {
        Kind::Button | Kind::Main | Kind::Ends | Kind::Warns => None,
        Kind::Tab(chosen) | Kind::Choice(chosen) => Some(chosen),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Also where nobody knows any more what the keyboard was at.
    #[test]
    fn the_keyboard_goes_only_to_what_is_reached() {
        let seen = |all: &[(&'static str, Option<Region>)]| -> Vec<Seen> {
            let of = |(name, region): &(&'static str, _)| Seen {
                name: (*name).into(),
                region: *region,
                place: None,
            };
            all.iter().map(of).collect()
        };
        let behind = [("page-overview", None), ("log-clear", Some(Region::Page))];
        let answers = [CANCEL, CONFIRM].map(|n| (n, Some(Region::Question)));
        let mut controls = Controls {
            now: seen(&[&behind[..], &answers].concat()),
            before: seen(&behind),
            ..Controls::default()
        };
        let to = |c: &Controls, from: Option<&'static str>, asks: bool| {
            let is_reached = |r| (r == Some(Region::Question)) == asks;
            c.instead(from.map(SharedString::from).as_ref(), is_reached)
        };
        for from in [None, Some("log-clear"), Some("gone")] {
            assert_eq!(
                to(&controls, from, true).as_deref(),
                Some(CANCEL),
                "{from:?}"
            );
        }
        assert_eq!(to(&controls, Some(CONFIRM), true), None, "it stays");
        controls.now = seen(&behind);
        assert_eq!(to(&controls, None, false).as_deref(), Some("page-overview"));
        assert_eq!(to(&controls, None, true), None, "nothing is");
    }
}

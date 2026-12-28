//! What can be pressed: each has a name by which the keyboard finds it again from one frame to the next, a ring round it
//! while the keyboard is at it, and its place, so that it can be scrolled into sight.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::accesskit::Action;
use gpui::prelude::*;
use gpui::{
    canvas, div, rems, App, Bounds, Context, Div, FocusHandle, Pixels, Role, SharedString,
    Stateful, Window,
};

use super::Shell;
use crate::theme::color;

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

    /// The handle of a part that the keyboard comes to so that it can be scrolled.
    pub fn part(&mut self, name: &'static str, region: Region, cx: &mut App) -> FocusHandle {
        self.now.push(Seen {
            name: name.into(),
            region: Some(region),
            place: None,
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

    fn is_there(&self, name: &str) -> bool {
        self.now.iter().any(|s| s.name == name)
    }

    /// What the keyboard is to go to, when what it was at is not there any more: the nearest that is (SM-REQ-138).
    pub fn instead(&self, focused: Option<&SharedString>) -> Option<SharedString> {
        if focused.is_some_and(|f| self.is_there(f)) {
            return None;
        }
        let was = focused.or(self.at.as_ref());
        let at = was
            .and_then(|w| self.before.iter().position(|s| s.name == *w))
            .unwrap_or(0);
        let after = self.before.iter().skip(at);
        let earlier = self.before.iter().take(at).rev();
        let near = after.chain(earlier).find(|s| self.is_there(&s.name));
        near.or(self.now.first()).map(|s| s.name.clone())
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
    /// One of the pages, or of the choices of a setting, and whether it is the one.
    Tab(bool),
    Choice(bool),
}

impl Shell {
    /// Those behind a question are not reached by the keyboard, or a screen reader, while there is one.
    pub(super) fn control(
        &self,
        name: impl Into<SharedString>,
        label: SharedString,
        kind: Kind,
        region: Option<Region>,
        cx: &mut Context<Self>,
        does: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) -> Stateful<Div> {
        let name = name.into();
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
        let reached = self.asking.is_none() || region == Some(Region::Question);
        let chosen = matches!(kind, Kind::Tab(true) | Kind::Choice(true));
        let (behind, text, edge) = match kind {
            _ if chosen => (colors.chosen, colors.on_chosen, colors.edge),
            Kind::Tab(_) => (colors.side, colors.text, colors.side),
            _ => (colors.card, colors.text, colors.edge),
        };
        let is_confirm = name == CONFIRM;
        let to = handle.clone();
        let pressed = cx.listener(move |this, _: &(), window, cx| {
            if reached {
                if is_confirm {
                    this.arm();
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
        let inside = div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py(rems(0.3))
            .rounded_md()
            .border_1()
            .border_color(color(edge))
            .bg(color(behind))
            .text_color(color(text))
            .when(!chosen, |d| d.hover(|d| d.bg(color(colors.hover))))
            // Which one it is does not hang on the colour alone.
            .when(matches!(kind, Kind::Choice(_)), |d| {
                let dot = div().size(rems(0.45)).rounded_full();
                let dot = dot.when(chosen, |d| d.bg(color(text)));
                let ring = div().size(rems(0.9)).flex_none().rounded_full().border_1();
                d.child(
                    ring.border_color(color(text))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(dot),
                )
            })
            .when(kind == Kind::Tab(true), |d| {
                d.font_weight(gpui::FontWeight::SEMIBOLD)
            })
            .child(div().min_w_0().child(label.clone()));
        let role = match kind {
            Kind::Button => Role::Button,
            Kind::Tab(_) => Role::Tab,
            Kind::Choice(_) => Role::RadioButton,
        };
        div()
            .id(name)
            .role(role)
            .aria_label(label)
            .when_some(as_chosen(kind), |d, chosen| match kind {
                Kind::Tab(_) => d.aria_selected(chosen),
                _ => d.aria_toggled(chosen.into()),
            })
            .track_focus(&handle.tab_stop(reached))
            .relative()
            .max_w_full()
            // Outside the control, so that it stands out from what is behind all of them.
            .p(rems(0.1))
            .rounded_lg()
            .border_2()
            .border_color(gpui::transparent_black())
            .focus(|d| d.border_color(color(colors.focus)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| does(this, window, cx)))
            // Without these GPUI presses with the pointer where the control is, and one that is scrolled out of sight
            // would press another, or nothing.
            .on_a11y_action(Action::Click, move |_, window, cx| pressed(&(), window, cx))
            .on_a11y_action(Action::Focus, move |_, window, cx| come_to(&(), window, cx))
            .child(mark.absolute().inset_0())
            .child(inside)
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
        let Some((region, at)) = self.controls.get_mut().arrived(window) else {
            return;
        };
        let read = std::mem::take(&mut self.controls.get_mut().read);
        if !read && !window.last_input_was_keyboard() {
            return;
        }
        let Some(handle) = self.scrolled(region) else {
            return;
        };
        let view = handle.bounds();
        let room = window.rem_size() / 2.;
        let mut offset = handle.offset();
        if at.top() < view.top() + room {
            offset.y += view.top() + room - at.top();
        } else if at.bottom() > view.bottom() - room {
            offset.y -= at.bottom() - view.bottom() + room;
        } else {
            return;
        }
        offset.y = offset.y.clamp(-handle.max_offset().y, gpui::px(0.));
        handle.set_offset(offset);
        cx.notify();
    }
}

fn as_chosen(kind: Kind) -> Option<bool> {
    match kind {
        Kind::Button => None,
        Kind::Tab(chosen) | Kind::Choice(chosen) => Some(chosen),
    }
}

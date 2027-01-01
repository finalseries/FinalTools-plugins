//! What was found of all three, side by side, for when the keyboard was given back.

use gpui::prelude::*;
use gpui::{div, px, BoxShadow, Div, FontWeight};
use lang::tr;

use super::{keyboard, list, mouse, pad, shadow};
use crate::say::{self, Verdict};
use crate::state::{Device, State};
use crate::theme;

/// `high` is what there is room for.
pub fn results(state: &State, wide: f32, high: f32) -> Div {
    let cards = Device::ALL.map(|device| card(device, state));
    div()
        .w(px(wide.min(924.)))
        .h(px(high.min(360.)))
        .flex()
        .gap(px(14.))
        .children(cards)
}

fn card(device: Device, state: &State) -> Div {
    let tried = say::tried(device, state);
    let (says, color) = match (tried, say::has_issue(device, state)) {
        (false, _) => (Verdict::Untried.word(), theme::dim()),
        (_, true) => (Verdict::Look.word(), theme::orange()),
        (_, false) => (Verdict::Works.word(), theme::green()),
    };
    let head = div()
        .flex_none()
        .h(px(44.))
        .px(px(16.))
        .flex()
        .items_center()
        .justify_between()
        .border_b_1()
        .border_color(theme::hair())
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(15.))
        .child(say::device(device))
        .child(div().text_size(px(13.)).text_color(color).child(says));
    // Short: a longer one would lie on the card beside it.
    let fall = shadow(0., 2., 5., gpui::rgba(0x00000018).into());
    let line = BoxShadow {
        spread_radius: px(0.5),
        ..shadow(0., 0., 0., theme::hair())
    };
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .rounded(px(16.))
        .bg(theme::pop())
        .shadow(vec![fall, line])
        .child(head)
        .child(match tried {
            true => div()
                .id(("results", device as usize))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(list::rows(device, state, true))
                .into_any_element(),
            false => untried(device, state).into_any_element(),
        })
}

fn untried(device: Device, state: &State) -> Div {
    let there = state.pad().is_some_and(|p| p.there);
    let (picture, says) = match device {
        Device::Keyboard => (keyboard::small(0.22), tr!("没碰过", "Not touched")),
        Device::Mouse => (mouse::picture(None, 110.), tr!("没碰过", "Not touched")),
        Device::Pad if there => (pad::picture(None, 150.), tr!("没碰过", "Not touched")),
        Device::Pad => (pad::picture(None, 150.), tr!("没有接上", "Not connected")),
    };
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(14.))
        .text_size(px(13.))
        .text_color(theme::dim())
        .child(div().opacity(0.5).child(picture))
        .child(says)
}

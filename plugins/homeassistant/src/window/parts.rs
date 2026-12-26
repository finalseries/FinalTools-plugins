//! What the rest is made of.

use gpui::prelude::*;
use gpui::{div, px, BoxShadow, Div, ElementId, FontWeight, Hsla, SharedString, Stateful};

use super::theme;

/// Windows' own signs.
pub const STAR: &str = "\u{E734}";
pub const STARRED: &str = "\u{E735}";
pub const MORE: &str = "\u{E712}";
pub const CLOSE: &str = "\u{E711}";
pub const NEXT: &str = "\u{E76C}";

pub fn faint(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(17.))
        .text_color(theme::faint())
        .child(text.into())
}

pub fn sign(of: &'static str, size: f32) -> Div {
    div()
        .flex_none()
        .font_family("Segoe MDL2 Assets")
        .text_size(px(size))
        .line_height(px(size))
        .child(of)
}

/// A sign to press, on a round.
pub fn round(id: impl Into<SharedString>, of: &'static str, size: f32) -> Stateful<Div> {
    let id = id.into();
    div()
        .id(id.clone())
        .debug_selector(|| id.into())
        .flex_none()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .text_color(theme::faint())
        .hover(|d| d.bg(theme::chosen()).text_color(theme::text()))
        .child(sign(of, size * 0.5))
}

fn plain(id: SharedString, label: SharedString) -> Stateful<Div> {
    div()
        .id(id.clone())
        .debug_selector(|| id.into())
        .flex_none()
        .h(px(28.))
        .px(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .rounded(px(8.))
        .text_size(px(12.))
        .cursor_pointer()
        .active(|d| d.opacity(0.7))
        .child(label)
}

pub fn button(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Stateful<Div> {
    plain(id.into(), label.into())
        .bg(theme::fill())
        .hover(|d| d.bg(theme::fill_hover()))
}

/// The one of a few that is meant to be pressed.
pub fn strong(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    color: Hsla,
) -> Stateful<Div> {
    plain(id.into(), label.into())
        .bg(color)
        .text_color(theme::on_accent())
        .font_weight(FontWeight::SEMIBOLD)
        .hover(|d| d.bg(color.opacity(0.88)))
}

/// One of a few, of which some are chosen.
pub fn chip(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .h(px(26.))
        .px(px(10.))
        .flex()
        .items_center()
        .rounded_full()
        .text_size(px(12.))
        .cursor_pointer()
        .when(on, |d| d.bg(theme::accent()).text_color(theme::on_accent()))
        .when(!on, |d| {
            d.bg(theme::fill()).hover(|d| d.bg(theme::fill_hover()))
        })
        .child(label.into())
}

/// A key as it is told of.
pub fn key(name: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .h(px(18.))
        .px(px(5.))
        .flex()
        .items_center()
        .rounded(px(5.))
        .bg(theme::fill())
        .text_size(px(11.))
        .text_color(theme::soft())
        .child(name.into())
}

/// How far something that is on, or is not, is on its way there.
pub fn lit(on: bool, part: f32) -> f32 {
    if on {
        part
    } else {
        1. - part
    }
}

pub fn toggle(id: impl Into<SharedString>, on: bool, part: f32) -> Stateful<Div> {
    let id = id.into();
    let at = lit(on, part);
    div()
        .id(id.clone())
        .debug_selector(|| id.into())
        .flex_none()
        .w(px(42.))
        .h(px(26.))
        .p(px(3.))
        .rounded_full()
        .cursor_pointer()
        .bg(theme::mix(theme::track(), theme::good(), at))
        .child(
            div()
                .size(px(20.))
                .ml(px(16. * at))
                .rounded_full()
                .bg(gpui::white())
                .shadow(shadow(1., 3.)),
        )
}

pub fn shadow(down: f32, blur: f32) -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(down), theme::shadow()).blur_radius(px(blur))]
}

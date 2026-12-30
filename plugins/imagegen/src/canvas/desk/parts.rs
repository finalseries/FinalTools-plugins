//! What everything over the canvas is made of.

use gpui::{
    div, img, point, prelude::*, px, svg, AnyElement, AnyView, App, BoxShadow, Context,
    CursorStyle, Div, Hsla, ObjectFit, Render, SharedString, Stateful, Window,
};

use super::shown::Shown;
use crate::canvas::theme;

pub(super) fn icon(data: &'static str, size: f32, color: Hsla) -> gpui::Svg {
    svg()
        .data(data.as_bytes())
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// The window spreads a shadow twice as far as a page on the web does.
fn shade(alpha: f32, down: f32, blur: f32) -> BoxShadow {
    BoxShadow {
        color: gpui::black().opacity(alpha),
        offset: point(px(0.), px(down)),
        blur_radius: px(blur / 2.),
        spread_radius: px(0.),
        inset: false,
    }
}

/// Of what lies on the canvas, as large as that is seen.
pub(super) fn resting(k: f32) -> Vec<BoxShadow> {
    let strong = if theme::dark() { 0.4 } else { 0.1 };
    vec![shade(0.06, k, 2. * k), shade(strong, 8. * k, 22. * k)]
}

/// Of what is held in the hand.
pub(super) fn lifted(k: f32) -> Vec<BoxShadow> {
    let strong = if theme::dark() { 0.65 } else { 0.25 };
    vec![shade(strong, 20. * k, 44. * k)]
}

pub(super) fn floating() -> Vec<BoxShadow> {
    let strong = if theme::dark() { 0.5 } else { 0.13 };
    let gleam = BoxShadow {
        color: theme::gleam(),
        offset: point(px(0.), px(1.)),
        blur_radius: px(0.),
        spread_radius: px(0.),
        inset: true,
    };
    vec![shade(0.05, 2., 6.), shade(strong, 12., 32.), gleam]
}

/// Something that lies over the canvas. The mouse does not get through.
pub(super) fn panel(round: f32) -> Div {
    div()
        .bg(theme::panel())
        .rounded(px(round))
        .border_1()
        .border_color(theme::edge())
        .shadow(floating())
        .occlude()
}

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .mt(px(6.))
            .px(px(9.))
            .py(px(5.))
            .rounded(px(8.))
            .bg(theme::text())
            .text_color(theme::panel())
            .font_family(FONT)
            .text_size(px(12.))
            .child(self.0.clone())
    }
}

pub(super) const FONT: &str = "Microsoft YaHei UI";

pub(super) fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |_, cx| cx.new(|_| Tip(text.clone())).into()
}

/// A round button with a picture on it.
pub(super) fn round(
    id: impl Into<gpui::ElementId>,
    data: &'static str,
    side: f32,
    says: impl Into<SharedString> + 'static,
) -> Stateful<Div> {
    colored(id, data, side, says, theme::text())
}

pub(super) fn colored(
    id: impl Into<gpui::ElementId>,
    data: &'static str,
    side: f32,
    says: impl Into<SharedString> + 'static,
    color: Hsla,
) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(side))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(side / 2.))
        .cursor(CursorStyle::PointingHand)
        .hover(|s| s.bg(theme::fill()))
        .tooltip(tip(says))
        .child(icon(data, (side * 0.56).min(20.), color))
}

/// A picture that fills what it is in.
pub(super) fn filled(shown: &Shown, round: f32) -> Option<AnyElement> {
    let Shown::There(image) = shown else {
        return None;
    };
    let picture = img(image.clone())
        .absolute()
        .inset_0()
        .size_full()
        .rounded(px(round))
        .object_fit(ObjectFit::Cover);
    Some(picture.into_any_element())
}

//! What the window and the cards are made of.

use gpui::prelude::*;
use gpui::{
    canvas, div, point, px, svg, App, BoxShadow, Canvas, Div, ElementId, Font, FontFallbacks,
    FontWeight, Hsla, MouseButton, PathBuilder, Role, SharedString, Stateful, Svg, Window,
};

use super::theme;
use crate::scene::Look;

macro_rules! drawn {
    ($box:literal $wide:literal $what:literal) => {
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 "##,
            $box,
            " ",
            $box,
            r##"" fill="none" stroke="#000" stroke-linecap="round" stroke-linejoin="round" stroke-width=""##,
            $wide,
            r##"">"##,
            $what,
            "</svg>"
        )
    };
}

const PHONE: &str = drawn!("40" "2.2" r#"<rect x="13" y="5" width="14" height="30" rx="3.5"/><path d="M18 31h4"/>"#);
const TABLET: &str =
    drawn!("40" "2.2" r#"<rect x="8" y="6" width="24" height="28" rx="3.5"/><path d="M18 30h4"/>"#);
const LAPTOP: &str =
    drawn!("40" "2.2" r#"<rect x="8" y="9" width="24" height="17" rx="2.5"/><path d="M4 31h32"/>"#);
const COMPUTER: &str = drawn!("40" "2.2" r#"<rect x="6" y="7" width="28" height="19" rx="2.5"/><path d="M20 26v6M14 33h12"/>"#);
pub const CLOSE: &str = drawn!("16" "1.6" r#"<path d="M4 4l8 8M12 4l-8 8"/>"#);
pub const SETTINGS: &str = drawn!("16" "1.6" r#"<path d="M2 5h6M12 5h2M2 11h2M8 11h6"/><circle cx="10" cy="5" r="1.8"/><circle cx="6" cy="11" r="1.8"/>"#);
pub const BACK: &str = drawn!("16" "1.6" r#"<path d="M10 3L5 8l5 5"/>"#);
pub const ON: &str = drawn!("16" "1.6" r#"<path d="M6 3l5 5-5 5"/>"#);
pub const AGAIN: &str = drawn!("16" "1.6" r#"<path d="M13 8a5 5 0 1 1-1.6-3.7M13 2.5v2.8h-2.8"/>"#);
pub const PLUS: &str = drawn!("16" "1.3" r#"<path d="M8 3v10M3 8h10"/>"#);
pub const FOLDER: &str = drawn!("16" "1.3" r#"<path d="M2 5a1.5 1.5 0 0 1 1.5-1.5h2.700l1.400 1.700h4.900A1.5 1.5 0 0 1 14 6.700v4.800a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.5z"/>"#);
pub const PASTE: &str = drawn!("16" "1.3" r#"<rect x="3" y="3" width="10" height="11" rx="2"/><path d="M6 3a2 2 0 0 1 4 0v1.200H6zM6 8h4M6 10.800h2.500"/>"#);
/// Files go in here.
pub const DROP: &str = drawn!("40" "1.8" r#"<path d="M20 6v18M12.500 16.500L20 24l7.500-7.500M6 25v5a4 4 0 0 0 4 4h20a4 4 0 0 0 4-4v-5"/>"#);
/// Somebody is looked for nearby.
pub const NEAR: &str = drawn!("40" "2.2" r#"<path d="M8 22a12 12 0 0 1 24 0M14 22a6 6 0 0 1 12 0"/><circle cx="20" cy="26" r="2"/>"#);
pub const TICK: &str = drawn!("16" "2.2" r#"<path d="M3.5 8.5l3 3 6-7"/>"#);

pub fn glyph(what: &'static str, size: f32, color: Hsla) -> Svg {
    svg()
        .data(what.as_bytes())
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// Letters as Windows has them, and Chinese ones that go with them.
pub fn font() -> Font {
    Font {
        fallbacks: Some(FontFallbacks::from_fonts(vec![
            "Segoe UI".into(),
            "Microsoft YaHei UI".into(),
        ])),
        ..gpui::font("Segoe UI Variable Text")
    }
}

pub fn shadow(y: f32, blur: f32, dark: f32) -> BoxShadow {
    BoxShadow {
        color: gpui::black().opacity(dark),
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset: false,
    }
}

/// A thin line around what lies on the window, and a little depth.
pub fn raised(d: Div) -> Div {
    d.border_1()
        .border_color(theme::line().opacity(0.6))
        .shadow(vec![shadow(2., 8., 0.07)])
}

/// Something that can be pressed, with the pointer or the keyboard, and what it is for those who do not see it.
pub fn tap(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        // The keyboard stays where one types.
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .focus_visible(|d| {
            d.shadow(vec![BoxShadow {
                color: theme::blue(),
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(2.),
                inset: false,
            }])
        })
}

/// How much a button wants to be pressed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    Plain,
    /// It does something that cannot be taken back lightly, and does not ask for it.
    Quiet,
    Strong,
}

pub fn button(id: &'static str, label: impl Into<SharedString>, weight: Weight) -> Stateful<Div> {
    let label = label.into();
    let (behind, color) = match weight {
        Weight::Plain => (theme::fill2(), theme::ink()),
        Weight::Quiet => (theme::fill2(), theme::blue()),
        Weight::Strong => (theme::button(), gpui::white()),
    };
    tap(id, label.clone())
        .h(px(36.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(10.))
        .bg(behind)
        .text_size(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color)
        .hover(|d| d.opacity(0.9))
        .active(|d| d.opacity(0.75))
        .child(label)
}

/// Words that do something.
pub fn link(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    let label = label.into();
    tap(id, label.clone())
        .flex_none()
        .px(px(8.))
        .py(px(4.))
        .rounded(px(7.))
        .text_size(px(13.))
        .line_height(px(18.))
        .text_color(theme::blue())
        .hover(|d| d.bg(theme::fill()))
        .active(|d| d.bg(theme::fill2()))
        .child(label)
}

/// A device: what it looks like in a circle.
pub fn disc(look: Look, size: f32, behind: Hsla) -> Div {
    let what = match look {
        Look::Phone => PHONE,
        Look::Tablet => TABLET,
        Look::Laptop => LAPTOP,
        Look::Computer => COMPUTER,
    };
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .bg(behind)
        .flex()
        .items_center()
        .justify_center()
        .child(glyph(what, size / 2., theme::ink()))
}

/// A part of a circle, from the top or `turn` of the way around.
pub fn arc(part: f32, turn: f32, color: Hsla) -> Canvas<()> {
    const WIDE: f32 = 2.8;
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let part = part.clamp(0., 1.);
            if part <= 0. {
                return;
            }
            let (middle, away) = (
                bounds.center(),
                f32::from(bounds.size.width) / 2. - WIDE / 2.,
            );
            let at = |of: f32| {
                let angle = (turn + part * of - 0.25) * std::f32::consts::TAU;
                middle + point(px(away * angle.cos()), px(away * angle.sin()))
            };
            let steps = (part * 72.).ceil().max(2.) as usize;
            let mut path = PathBuilder::stroke(px(WIDE));
            path.move_to(at(0.));
            for step in 1..=steps {
                path.line_to(at(step as f32 / steps as f32));
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
}

/// Beside the pointer.
pub struct Tip(SharedString);

pub fn tip(words: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView {
    let words = words.into();
    move |_, cx| cx.new(|_| Tip(words.clone())).into()
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .font(font())
            .max_w(px(280.))
            .px(px(9.))
            .py(px(5.))
            .rounded(px(7.))
            .bg(theme::card())
            .border_1()
            .border_color(theme::line())
            .shadow(vec![shadow(4., 14., 0.16)])
            .text_size(px(12.))
            .line_height(px(17.))
            .text_color(theme::ink())
            .child(self.0.clone())
    }
}

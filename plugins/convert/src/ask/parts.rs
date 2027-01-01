//! What both windows are made of.

use gpui::prelude::*;
use gpui::{
    div, font, point, px, App, BoxShadow, Div, ElementId, Font, FontFallbacks, FontWeight, Role,
    SharedString, Stateful, Window,
};

use super::theme;

/// Letters as Windows has them, and Chinese ones that go with them.
pub fn letters() -> Font {
    Font {
        fallbacks: Some(FontFallbacks::from_fonts(vec![
            "Segoe UI".into(),
            "Microsoft YaHei UI".into(),
        ])),
        ..font("Segoe UI Variable Text")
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

/// A line around something, outside of it.
pub fn ring(color: gpui::Hsla, wide: f32) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(wide),
        inset: false,
    }
}

/// Something that can be pressed, and what it is for those who do not see it.
pub fn tap(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    does: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id = id.into();
    let name = id.to_string();
    div()
        .id(id)
        .debug_selector(move || name.clone())
        .role(Role::Button)
        .aria_label(label)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .on_click(move |_, window, cx| does(window, cx))
}

/// One of the two at the foot. The `strong` one is what Enter does; without `on` it does nothing.
pub fn button(
    id: &'static str,
    label: &'static str,
    strong: bool,
    on: bool,
    does: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let all = tap(id, label, does).flex_1().h(px(34.)).rounded(px(17.));
    let all = match strong {
        true => all
            .bg(theme::button())
            .text_color(gpui::white())
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|d| d.opacity(0.9)),
        false => all.bg(theme::fill()).hover(|d| d.bg(theme::over())),
    };
    all.when(!on, |d| d.opacity(0.4).cursor_default())
        .child(label)
}

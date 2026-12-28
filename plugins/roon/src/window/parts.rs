//! What the rest is made of: buttons, bars, covers.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    canvas, div, img, px, AnyView, App, Bounds, BoxShadow, ClickEvent, Div, Hsla, MouseButton,
    ObjectFit, Pixels, Point, RenderImage, SharedString, Stateful, Window,
};

use super::icons::{self, icon};
use super::theme;

thread_local! {
    /// What a press does now, for the icons where that changes, by their ids. A tip that is up is not made anew.
    static SAID: RefCell<HashMap<SharedString, SharedString>> = RefCell::default();
}

/// The words for an icon, or the id of one in [`SAID`].
enum Tip {
    Words(SharedString),
    Of(SharedString),
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let words = match self {
            Tip::Words(words) => words.clone(),
            Tip::Of(id) => SAID.with_borrow(|said| said.get(id).cloned().unwrap_or_default()),
        };
        let name = words.clone();
        div()
            .debug_selector(move || format!("tip-{name}"))
            .px_2()
            .py(px(4.))
            .rounded(px(6.))
            .bg(theme::raised())
            .border_1()
            .border_color(theme::line())
            .text_color(theme::text())
            .text_size(px(12.))
            .font_family("Microsoft YaHei UI")
            .child(words)
    }
}

pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |_, cx| {
        let text = text.clone();
        cx.new(|_| Tip::Words(text)).into()
    }
}

/// The same for an icon whose words change while they are looked at.
pub fn tip_of(
    id: impl Into<SharedString>,
    words: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let id = id.into();
    SAID.with_borrow_mut(|said| said.insert(id.clone(), words.into()));
    move |_, cx| {
        let id = id.clone();
        cx.new(|_| Tip::Of(id)).into()
    }
}

/// An icon to press, on a round of `size`. One that cannot be pressed now stays in its place.
pub fn button(
    id: &'static str,
    of: &'static str,
    sizes: (f32, f32),
    words: &'static str,
    press: Option<impl Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
) -> Stateful<Div> {
    button_in(id.into(), id, of, sizes, words, press)
}

/// The same where there are several of that id with words of their own: `said` is another one for each.
pub fn button_in(
    said: SharedString,
    id: &'static str,
    of: &'static str,
    (size, drawn): (f32, f32),
    words: &'static str,
    press: Option<impl Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
) -> Stateful<Div> {
    let color = if press.is_some() {
        theme::text()
    } else {
        theme::faint()
    };
    let round = div()
        .id(id)
        .debug_selector(|| id.into())
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .child(icon(of, drawn, color));
    match press {
        None => round,
        Some(press) => round
            .hover(|s| s.bg(theme::fill()))
            .active(|s| s.opacity(0.6))
            .when(!words.is_empty(), |d| d.tooltip(tip_of(said, words)))
            .on_click(move |e, window, cx| {
                cx.stop_propagation();
                press(e, window, cx);
            }),
    }
}

/// Where on a bar that is, from 0 to 1.
pub fn part(bar: Bounds<Pixels>, at: Point<Pixels>) -> f32 {
    let wide = f32::from(bar.size.width);
    if wide <= 0. {
        return 0.;
    }
    (f32::from(at.x - bar.left()) / wide).clamp(0., 1.)
}

/// How a bar is drawn: its colour, whether it has a knob while the pointer is on it, and how thick it is, before and then.
/// One that is `held` is drawn so wherever the pointer went.
#[derive(Clone, Copy)]
pub struct Line {
    pub fill: Hsla,
    pub knob: bool,
    pub thin: f32,
    pub thick: f32,
    pub held: bool,
}

impl Line {
    pub fn of(fill: Hsla) -> Line {
        Line {
            fill,
            knob: true,
            thin: 4.,
            thick: 6.,
            held: false,
        }
    }
}

/// The bars of the window that is not in FinalTools' panel.
pub fn plain() -> Line {
    Line {
        knob: false,
        ..Line::of(theme::text().opacity(0.75))
    }
}

/// A thin bar, full up to `part`, that is easy to hit. Where it is drawn is left in `place`.
pub fn bar(
    id: impl Into<SharedString>,
    part: f32,
    place: Rc<Cell<Bounds<Pixels>>>,
    look: Line,
    press: Option<impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static>,
) -> Stateful<Div> {
    let id: SharedString = id.into();
    let name = id.to_string();
    let group = SharedString::from(format!("{id}-bar"));
    let may = press.is_some();
    let Line {
        fill,
        knob,
        thin,
        thick,
        held,
    } = look;
    let line = div()
        .relative()
        .w_full()
        .h(px(if held { thick } else { thin }))
        .rounded(px(3.))
        .bg(theme::track())
        .when(may, |d| d.group_hover(group.clone(), |s| s.h(px(thick))))
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .w(gpui::relative(part.clamp(0., 1.)))
                .rounded(px(3.))
                .bg(if may { fill } else { fill.opacity(0.55) })
                .when(may && knob, |d| {
                    d.child(
                        div()
                            .absolute()
                            .right(px(-5.))
                            .top(px(thick / 2. - 5.))
                            .size(px(10.))
                            .rounded_full()
                            // White over every colour, as the knobs of FinalTools' own.
                            .bg(gpui::white())
                            .shadow(vec![
                                BoxShadow::new(px(0.), px(0.), gpui::black().opacity(0.25))
                                    .spread_radius(px(0.75)),
                                BoxShadow::new(px(0.), px(1.), gpui::black().opacity(0.25))
                                    .blur_radius(px(3.)),
                            ])
                            .when(!held, |d| {
                                d.invisible().group_hover(group.clone(), |s| s.visible())
                            }),
                    )
                }),
        );
    let whole = div()
        .id(id)
        .debug_selector(|| name)
        .group(group)
        .relative()
        .flex_1()
        .h(px(16.))
        .flex()
        .items_center()
        .child(
            canvas(move |bounds, _, _| place.set(bounds), |_, _, _, _| ())
                .absolute()
                .size_full(),
        )
        .child(line);
    match press {
        None => whole,
        Some(press) => whole
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, press),
    }
}

/// A cover, or its place.
pub fn cover(picture: Option<Arc<RenderImage>>, size: f32, round: f32) -> Div {
    let place = div()
        .size(px(size))
        .flex_none()
        .rounded(px(round))
        .bg(theme::blank());
    match picture {
        Some(picture) => place.child(
            img(picture)
                .size_full()
                .rounded(px(round))
                .object_fit(ObjectFit::Cover),
        ),
        None => place.flex().items_center().justify_center().child(icon(
            icons::note,
            (size * 0.4).min(72.),
            theme::faint(),
        )),
    }
}

pub fn shadow(color: Hsla, down: f32, blur: f32) -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(down), color).blur_radius(px(blur))]
}

/// `3:51`, and with hours `1:02:03`.
pub fn time(seconds: f64) -> String {
    let all = seconds.max(0.) as u64;
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

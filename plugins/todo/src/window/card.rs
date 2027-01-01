//! The cards: what is due, and what can be done about it. They leave the keyboard where it is, and none goes by itself.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    canvas, div, ease_out_quint, point, px, svg, Animation, AnimationExt, AnyElement, BoxShadow,
    ClickEvent, Context, Div, ElementId, Font, FontFallbacks, FontWeight, MouseButton, Role,
    ScrollHandle, SharedString, Stateful, Window,
};

use super::{native, theme, Say};
use crate::scene::{Act, Card, Scene};
use crate::win;

/// A card, what is between it and the edge of the screen, and room for its shadow on the other sides.
const CARD: f32 = 348.;
const EDGE: f32 = 16.;
const ROOM: f32 = 40.;
const GAP: f32 = 10.;
/// The window's size before the cards are known.
pub const WIDE: f32 = ROOM + CARD + EDGE;
pub const HIGH: f32 = 200.;

const CLOSE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-linecap="round" stroke-width="1.6"><path d="M4 4l8 8M12 4l-8 8"/></svg>"##;

pub struct Cards {
    scene: Scene,
    say: Say,
    /// The height of all of them and what is around them, once drawn.
    high: f32,
    /// For when there is no room for them all.
    scroll: ScrollHandle,
}

impl Cards {
    pub fn new(scene: Scene, say: Say) -> Cards {
        Cards {
            scene,
            say,
            high: 0.,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn told(&mut self, scene: Scene, cx: &mut Context<Self>) {
        let there = |c: &Card| self.scene.cards.iter().any(|old| old.id == c.id);
        // One that only came up from behind the others, as one was seen to, is not news.
        let count = |s: &Scene| s.cards.len() + s.more;
        let new = scene.cards.iter().any(|c| !there(c)) && count(&scene) > count(&self.scene);
        if new && scene.sound {
            win::ring();
        }
        self.scene = scene;
        cx.notify();
    }

    /// The window is as large as what is in it, if the screen is.
    fn measured(&mut self, high: f32, window: &mut Window, cx: &mut Context<Self>) {
        if (high - self.high).abs() < 0.5 {
            return;
        }
        self.high = high;
        let scale = window.scale_factor();
        let points = |of: f32| (of * scale).round() as i32;
        let (wide, high) = (points(WIDE), points(high));
        if let Some(window) = native(window) {
            // Windows says at once that it is another size, which is heard only when this is over.
            cx.spawn(async move |_, _| win::corner(window, wide, high))
                .detach();
        }
    }

    fn act(&self, act: Act) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
        let say = self.say.clone();
        move |_, _, _| say(act.clone())
    }

    fn card(&self, card: &Card) -> AnyElement {
        let id = || card.id.clone();
        let head = div()
            .flex()
            .items_start()
            .gap(px(10.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .text_color(theme::ink2())
                            .child(format!("待办 · {}", card.due)),
                    )
                    .child(
                        div()
                            .mt(px(4.))
                            .text_size(px(16.))
                            .line_height(px(23.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_clamp(4)
                            .child(card.title.clone()),
                    ),
            )
            .child(
                tap("close", "知道了")
                    .flex_none()
                    .size(px(24.))
                    .mt(px(-3.))
                    .mr(px(-5.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .hover(|d| d.bg(theme::fill()))
                    .active(|d| d.opacity(0.7))
                    .child(svg().data(CLOSE).size(px(14.)).text_color(theme::ink2()))
                    .on_click(self.act(Act::Close(id()))),
            );
        let row = div()
            .mt(px(16.))
            .flex()
            .gap(px(8.))
            .child(button("later", "10 分钟后", false).on_click(self.act(Act::Later(id()))))
            .child(
                button("tomorrow", card.tomorrow.clone(), false)
                    .on_click(self.act(Act::Tomorrow(id()))),
            )
            .child(button("done", "完成", true).on_click(self.act(Act::Done(id()))));
        let slow = Animation::new(Duration::from_millis(420)).with_easing(ease_out_quint());
        let named: SharedString = card.id.clone().into();
        let selector = named.clone();
        div()
            .id(ElementId::Name(named.clone()))
            .role(Role::AlertDialog)
            .aria_label(card.title.clone())
            .debug_selector(move || format!("card-{selector}"))
            .w(px(CARD))
            .relative()
            .child(ground().p(px(18.)).child(head).child(row))
            .with_animation(
                ElementId::Name(format!("in-{named}").into()),
                slow,
                |d, part| d.left(px(28. * (1. - part))).opacity(part),
            )
            .into_any_element()
    }

    /// What is said of those that are not up.
    fn rest(&self) -> Div {
        let more = self.scene.more;
        ground()
            .pl(px(18.))
            .pr(px(10.))
            .py(px(10.))
            .flex()
            .items_center()
            .justify_between()
            .text_size(px(13.))
            .line_height(px(18.))
            .child(
                div()
                    .text_color(theme::ink2())
                    .child(format!("还有 {more} 件到时间了")),
            )
            .child(
                tap("all", "全部知道了")
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(7.))
                    .text_color(theme::blue())
                    .hover(|d| d.bg(theme::fill()))
                    .active(|d| d.opacity(0.7))
                    .child("全部知道了")
                    .on_click(self.act(Act::CloseAll)),
            )
    }
}

/// What a card is on.
fn ground() -> Div {
    div()
        .w(px(CARD))
        .rounded(px(20.))
        .bg(theme::card())
        .border_1()
        .border_color(theme::line())
        .shadow(vec![BoxShadow {
            color: gpui::black().opacity(0.2),
            offset: point(px(0.), px(3.)),
            blur_radius: px(10.),
            spread_radius: px(0.),
            inset: false,
        }])
        .text_color(theme::ink())
}

/// Something that can be pressed, with the pointer or the keyboard, and what it is for those who do not see it.
fn tap(id: &'static str, label: impl Into<SharedString>) -> Stateful<Div> {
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

fn button(id: &'static str, label: impl Into<SharedString>, strong: bool) -> Stateful<Div> {
    let label = label.into();
    let (behind, color) = match strong {
        true => (theme::button(), gpui::white()),
        false => (theme::fill(), theme::ink()),
    };
    tap(id, label.clone())
        .flex_1()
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

/// Letters as Windows has them, and Chinese ones that go with them.
fn font() -> Font {
    Font {
        fallbacks: Some(FontFallbacks::from_fonts(vec![
            "Segoe UI".into(),
            "Microsoft YaHei UI".into(),
        ])),
        ..gpui::font("Segoe UI Variable Text")
    }
}

impl Render for Cards {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let me = cx.entity();
        let cards: Vec<_> = self.scene.cards.iter().map(|c| self.card(c)).collect();
        let measure = canvas(
            move |bounds, window, cx| {
                let high = f32::from(bounds.size.height);
                me.update(cx, |cards, cx| cards.measured(high, window, cx));
            },
            |_, _, _, _| (),
        );
        div()
            .id("cards")
            .size_full()
            .font(font())
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            // They are at the lower edge.
            .child(div().flex_1())
            .child(
                div()
                    .relative()
                    .flex_none()
                    .pt(px(ROOM))
                    .pb(px(EDGE))
                    .pl(px(ROOM))
                    .flex()
                    .flex_col()
                    .gap(px(GAP))
                    .children(cards)
                    .when(self.scene.more > 0, |d| d.child(self.rest()))
                    .child(measure.absolute().inset_0()),
            )
    }
}

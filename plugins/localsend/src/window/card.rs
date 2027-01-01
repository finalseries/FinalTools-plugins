//! The cards at the corner of the screen: who wants to send something, how far it is, and what came. They leave the keyboard
//! where it is, and none of them says yes by itself or with Enter.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    canvas, div, ease_out_quint, px, relative, Animation, AnimationExt, AnyElement, ClipboardItem,
    Context, FontWeight, Role, ScrollHandle, Toggled, Window,
};

use lang::{tr, trf};

use super::parts::{button, disc, font, glyph, shadow, tap, Weight, TICK};
use super::{native, theme, Say};
use crate::proto::size;
use crate::scene::{Act, Answer, Card, Face};
use crate::win;

/// A card, what is between it and the edge of the screen, and room for its shadow on the other sides.
const CARD: f32 = 348.;
const EDGE: f32 = 16.;
const ROOM: f32 = 40.;
const GAP: f32 = 10.;
/// The window's size before the cards are known.
pub const WIDE: f32 = ROOM + CARD + EDGE;
pub const HIGH: f32 = 280.;
/// How long a card says that its text was copied.
const COPIED: Duration = Duration::from_millis(1200);

pub struct Cards {
    all: Vec<Card>,
    say: Say,
    /// They are in the panel, at its corner and no higher than it, and not a window of their own.
    inside: bool,
    /// Those on which the person agreed to be asked no more.
    always: HashSet<u64>,
    /// Those whose text was to be copied, and whether it was.
    copied: HashMap<u64, bool>,
    /// The height of all of them and what is around them, once drawn.
    high: f32,
    /// For when there is no room for them all.
    scroll: ScrollHandle,
}

impl Cards {
    pub fn new(all: Vec<Card>, say: Say, inside: bool) -> Cards {
        Cards {
            all,
            say,
            inside,
            always: HashSet::new(),
            copied: HashMap::new(),
            high: 0.,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn told(&mut self, all: Vec<Card>, cx: &mut Context<Self>) {
        self.always.retain(|id| all.iter().any(|c| c.id == *id));
        self.copied.retain(|id, _| all.iter().any(|c| c.id == *id));
        // The newest is the lowest.
        let new = |c: &Card| self.all.iter().all(|old| old.id != c.id);
        if all.iter().any(new) {
            self.scroll.scroll_to_bottom();
        }
        self.all = all;
        cx.notify();
    }

    /// The window is as large as what is in it, if the screen is.
    fn measured(&mut self, high: f32, window: &mut Window, cx: &mut Context<Self>) {
        if self.inside || (high - self.high).abs() < 0.5 {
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

    fn copy(&mut self, id: u64, text: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
        // It does not say when another program holds the clipboard.
        let plain = |text: &str| text.replace("\r\n", "\n");
        let there = cx.read_from_clipboard().and_then(|held| held.text());
        let done = there.is_some_and(|there| plain(&there) == plain(text));
        self.copied.insert(id, done);
        cx.notify();
        if !done {
            return;
        }
        cx.spawn(async move |cards, cx| {
            cx.background_executor().timer(COPIED).await;
            let _ = cards.update(cx, |cards, _| (cards.say)(Act::Dismiss(id)));
        })
        .detach();
    }

    fn card(&self, card: &Card, cx: &mut Context<Self>) -> AnyElement {
        let id = card.id;
        let (title, about) = says(card);
        let broken = matches!(card.face, Face::Broken { .. });
        let head = div()
            .flex()
            .items_center()
            .gap(px(14.))
            .child(disc(card.look, 52., theme::fill2()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(15.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_clamp(2)
                            .child(title),
                    )
                    .child(
                        div()
                            .flex()
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .text_color(if broken { theme::red() } else { theme::ink2() })
                            .when(!card.secure, |d| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .text_color(theme::amber())
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(tr!("未加密", "Not encrypted")),
                                )
                                .child(div().flex_none().child(" · "))
                            })
                            .child(div().min_w_0().line_clamp(3).child(about)),
                    ),
            );
        let row = div().mt(px(16.)).flex().gap(px(8.));
        let act = |act: Act| {
            let say = self.say.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, _: &mut gpui::App| say(act.clone())
        };
        let close = |weight| {
            button("close", tr!("关闭", "Close"), weight)
                .flex_1()
                .on_click(act(Act::Dismiss(id)))
        };
        let folder = |at: &std::path::Path| {
            let at = at.to_path_buf();
            button("folder", tr!("打开文件夹", "Open Folder"), Weight::Strong)
                .flex_1()
                .on_click(cx.listener(move |cards, _, _, cx| {
                    win::let_front();
                    cx.reveal_path(&at);
                    (cards.say)(Act::Dismiss(id));
                }))
        };
        let body = div().child(head);
        let body = match &card.face {
            Face::Ask { names, count, .. } => {
                let more = count - names.len().min(*count);
                let mut text = names.join(lang::comma());
                if more > 0 {
                    text += &trf!("，还有 {more} 个", ", and {more} more");
                }
                let on = self.always.contains(&id);
                let yes = if on { Answer::Always } else { Answer::Yes };
                body.child(
                    div()
                        .mt(px(14.))
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .text_color(theme::ink2())
                        .line_clamp(3)
                        .child(text),
                )
                // One that has not shown who it is cannot be known again.
                .when(card.secure, |d| d.child(self.agree(id, on, cx)))
                .child(
                    row.child(
                        button("no", tr!("拒绝", "Decline"), Weight::Plain)
                            .flex_1()
                            .on_click(act(Act::Answer(id, Answer::No))),
                    )
                    .child(
                        button("yes", tr!("接收", "Accept"), Weight::Quiet)
                            .flex_1()
                            .on_click(act(Act::Answer(id, yes))),
                    ),
                )
            }
            Face::Coming { transfer, part, .. } => body
                .child(
                    div()
                        .mt(px(16.))
                        .h(px(5.))
                        .rounded_full()
                        .bg(theme::fill2())
                        .child(
                            div()
                                .h_full()
                                .rounded_full()
                                .bg(theme::blue())
                                .w(relative(part.clamp(0., 1.))),
                        ),
                )
                .child(
                    row.child(
                        button("stop", tr!("取消", "Cancel"), Weight::Plain)
                            .flex_1()
                            .on_click(act(Act::Cancel(*transfer))),
                    ),
                ),
            Face::Over { at, .. } | Face::Broken { at, .. } => body.child(
                row.child(close(Weight::Plain))
                    .children(at.as_deref().map(folder)),
            ),
            Face::Text(text) => {
                let label = match self.copied.get(&id) {
                    None => tr!("复制", "Copy"),
                    Some(true) => tr!("已复制", "Copied"),
                    Some(false) => tr!("没有复制 · 重试", "Not Copied · Retry"),
                };
                let text_ = text.clone();
                body.child(
                    div()
                        .id("text")
                        .mt(px(14.))
                        .max_h(px(138.))
                        .overflow_y_scroll()
                        .text_size(px(15.))
                        .line_height(px(23.))
                        .child(text.clone()),
                )
                .child(
                    row.child(close(Weight::Plain)).child(
                        button("copy", label, Weight::Strong)
                            .flex_1()
                            .on_click(cx.listener(move |cards, _, _, cx| {
                                cards.copy(id, &text_, cx);
                            })),
                    ),
                )
            }
        };
        let body = body
            .w(px(CARD))
            .p(px(18.))
            .rounded(px(20.))
            .bg(theme::card())
            .border_1()
            .border_color(theme::line())
            .shadow(vec![shadow(3., 10., 0.2)])
            .text_color(theme::ink());
        let slow = Animation::new(Duration::from_millis(420)).with_easing(ease_out_quint());
        div()
            .id(("card", id))
            .role(Role::AlertDialog)
            .aria_label(card.who.clone())
            .debug_selector(|| format!("card-{id}"))
            .w(px(CARD))
            .relative()
            // What is under it in the panel is not pressed through it.
            .when(self.inside, |d| d.occlude())
            .child(body)
            .with_animation(("in", id), slow, |d, part| {
                d.left(px(28. * (1. - part))).opacity(part)
            })
            .into_any_element()
    }

    fn agree(&self, id: u64, on: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let words = tr!(
            "以后自动接收此设备的文件",
            "Always accept files from this device"
        );
        tap("always", words)
            .role(Role::CheckBox)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .mt(px(14.))
            .flex()
            .items_center()
            .gap(px(9.))
            .rounded(px(5.))
            .text_size(px(13.))
            .line_height(px(18.))
            .text_color(theme::ink2())
            .child(
                div()
                    .size(px(16.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .map(|d| match on {
                        true => d.bg(theme::button()).child(glyph(TICK, 11., gpui::white())),
                        false => d.border_1().border_color(theme::ink3()),
                    }),
            )
            .child(words)
            .on_click(cx.listener(move |cards, _, _, cx| {
                if !cards.always.remove(&id) {
                    cards.always.insert(id);
                }
                cx.notify();
            }))
    }
}

/// What a card says: who it is or what became of it, and more of it under that.
pub(super) fn says(card: &Card) -> (String, String) {
    let who = &card.who;
    match &card.face {
        Face::Ask { count, size: s, .. } => (
            who.clone(),
            trf!(zh: ("想发送 {count} 个文件，{}", size(*s)), en: ("Wants to send {} ({})", lang::count(*count, "file", "files"), size(*s))),
        ),
        Face::Coming { what, part, .. } => (
            who.clone(),
            match part {
                0. => trf!(zh: ("正在接收{}", apart(what)), en: ("Receiving {what}")),
                part => {
                    trf!(zh: ("正在接收{}，{:.0}%", apart(what), (part * 100.).floor()), en: ("Receiving {what} · {:.0}%", (part * 100.).floor()))
                }
            },
        ),
        Face::Over {
            what, out: true, ..
        } => (
            trf!(zh: ("已发送{}", apart(what)), en: ("Sent {what}")),
            trf!("发给「{who}」", "To {who}"),
        ),
        Face::Over { what, .. } => (
            trf!(zh: ("已收到{}", apart(what)), en: ("Received {what}")),
            trf!("来自「{who}」", "From {who}"),
        ),
        Face::Broken { why, out: true, .. } => (
            trf!("没有发给「{who}」", "Couldn’t send to {who}"),
            why.clone(),
        ),
        Face::Broken { why, .. } => (
            trf!(
                "没有收完「{who}」发来的文件",
                "Couldn’t receive all files from {who}"
            ),
            why.clone(),
        ),
        Face::Text(_) => (who.clone(), tr!("发来文字", "Sent you some text").into()),
    }
}

/// Behind Chinese words: digits and Latin letters stand a little away from them.
fn apart(what: &str) -> String {
    let near = !what.starts_with(|c: char| c.is_ascii());
    if near {
        what.into()
    } else {
        format!(" {what}")
    }
}

impl Render for Cards {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Someone who looks at an upper one is not disturbed by what only changed.
        if -self.scroll.offset().y >= self.scroll.max_offset().y - px(1.) {
            self.scroll.scroll_to_bottom();
        }
        let me = cx.entity();
        let cards: Vec<_> = self.all.iter().map(|c| self.card(c, cx)).collect();
        let measure = canvas(
            move |bounds, window, cx| {
                let high = f32::from(bounds.size.height);
                me.update(cx, |cards, cx| cards.measured(high, window, cx));
            },
            |_, _, _, _| (),
        );
        div()
            .id("cards")
            .map(|d| match self.inside {
                true => d.w_full().max_h(window.viewport_size().height),
                false => d.size_full(),
            })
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
                    .child(measure.absolute().inset_0()),
            )
    }
}

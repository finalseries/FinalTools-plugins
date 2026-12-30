//! The boxes and the links, as they are seen from where the person looks.

use gpui::{
    canvas, div, fill, img, point, px, size, svg, AnyElement, App, BorderStyle, Bounds, BoxShadow,
    CursorStyle, FontWeight, Hsla, MouseButton, MouseMoveEvent, MouseUpEvent, ObjectFit,
    PathBuilder,
};

use super::shown::{Shown, SMALL, TINY};
use super::*;
use crate::api::{self, Lane};
use crate::canvas::graph::Node;
use crate::canvas::icons;
use crate::canvas::layout::{
    Area, CHIPS, DRAW, FOOT, GAP, HEAD, NAME, NEAR, PAD, PICTURE, ROWS, TEXT,
};

/// Between two dots on the canvas.
const DOTS: f32 = 28.;

pub(super) fn icon(data: &'static str, size: Pixels, color: Hsla) -> gpui::Svg {
    svg()
        .data(data.as_bytes())
        .size(size)
        .flex_none()
        .text_color(color)
}

/// The mouse was let go where it was pressed.
fn still(e: &gpui::ClickEvent) -> bool {
    match e {
        gpui::ClickEvent::Mouse(e) => {
            let by = e.up.position - e.down.position;
            f32::from(by.x).hypot(f32::from(by.y)) <= super::hands::SLACK
        }
        _ => true,
    }
}

fn at((x, y): (f32, f32)) -> Point<Pixels> {
    point(px(x), px(y))
}

/// What a box shows of its picture, and of those that go into it.
#[derive(Default)]
pub(super) struct Seen {
    own: Option<Shown>,
    into: Vec<(Id, Option<Shown>)>,
}

/// Its two ends, its colour, and whether it is a thick one.
type Line = ([(f32, f32); 2], Hsla, bool);

/// What lies behind the boxes, and is painted at once.
pub(super) struct Lines {
    view: View,
    links: Vec<Line>,
}

impl Desk {
    /// Whether a box is in sight, or nearly.
    fn sees(&self, node: &Node) -> bool {
        let (x, y) = self.view.world((0., 0.));
        let (w, h) = (self.room.0 / self.view.k, self.room.1 / self.view.k);
        layout::area(&self.board, node).meets(&Area { x, y, w, h })
    }

    pub(super) fn in_sight(&self) -> Vec<Id> {
        let nodes = self.board.graph.nodes.iter();
        nodes.filter(|n| self.sees(n)).map(|n| n.id).collect()
    }

    pub(super) fn look_at(&mut self, id: Id, cx: &mut Context<Self>) -> Seen {
        let into = self.board.graph.references(id);
        let name = |d: &Self, id| d.board.picture(id).map(String::from);
        let own = name(self, id).map(|n| self.picture(&n, SMALL, cx));
        let each = into.into_iter().map(|from| {
            let shown = name(self, from).map(|n| self.picture(&n, TINY, cx));
            (from, shown)
        });
        Seen {
            into: each.collect(),
            own,
        }
    }

    fn color(&self, from: Id) -> Hsla {
        if self.board.graph.is_words(from) {
            theme::words()
        } else {
            theme::accent()
        }
    }

    pub(super) fn lines(&self) -> Lines {
        let wire = match &self.hold {
            Some(Hold::Wire(wire)) => Some(wire),
            _ => None,
        };
        let links = self.board.graph.links.iter();
        let links = links.filter(|l| wire.is_none_or(|w| w.loose != Some(**l)));
        let links = links.filter_map(|l| {
            let ends = layout::ends(&self.board, *l)?;
            let picked = self.link == Some(*l);
            let color = self.color(l.from);
            Some((
                ends,
                if picked { color } else { color.opacity(0.7) },
                picked,
            ))
        });
        Lines {
            view: self.view,
            links: links.collect(),
        }
    }

    /// The link that is being pulled, which lies on the boxes.
    pub(super) fn wire(&self) -> Option<Lines> {
        let Some(Hold::Wire(wire)) = &self.hold else {
            return None;
        };
        let node = self.board.graph.node(wire.id)?;
        let own = layout::socket(&self.board, node, wire.socket)?;
        let link = self.would_be(wire);
        let fits = link.is_none_or(|l| self.refuses(wire, l).is_none());
        // It goes to where it would be.
        let end = link.filter(|_| fits).and_then(|l| {
            layout::ends(&self.board, l).map(|e| e[usize::from(wire.socket == Socket::Out)])
        });
        let end = end.unwrap_or(wire.at);
        let ends = match wire.socket {
            Socket::Out => [own, end],
            _ => [end, own],
        };
        let color = match (fits, wire.socket) {
            (false, _) => theme::danger(),
            (true, Socket::Out) => self.color(wire.id),
            (true, Socket::Words) => theme::words(),
            (true, Socket::Pictures) => theme::accent(),
        };
        Some(Lines {
            view: self.view,
            links: vec![(ends, color, true)],
        })
    }

    /// The box, with all that is in it.
    pub(super) fn show_box(
        &self,
        id: Id,
        seen: Seen,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let node = self.board.graph.node(id)?;
        let area = layout::area(&self.board, node);
        let k = self.view.k;
        let z = |v: f32| px(v * k);
        let (left, top) = self.view.screen((area.x, area.y));
        let picked = self.picked.contains(&id);
        let inside = match &node.kind {
            Kind::Words { .. } => self.words_inside(id, cx),
            Kind::Picture(given) => self.picture_inside(id, given, seen, cx),
            Kind::Draw(draw) => self.draw_inside(id, draw, seen, cx),
        };
        // A wire that is let go now goes there.
        let aimed = match &self.hold {
            Some(Hold::Wire(wire)) => {
                self.aim(wire) == Some(id)
                    && self
                        .would_be(wire)
                        .is_some_and(|l| self.refuses(wire, l).is_none())
            }
            _ => false,
        };
        let marked = (picked || aimed).then(|| {
            div()
                .absolute()
                .inset(px(-1.))
                .rounded(z(14.))
                .border_2()
                .border_color(theme::accent())
        });
        let one = div()
            .id(("box", id))
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(z(area.w))
            .h(z(area.h))
            .block_mouse_except_scroll()
            .cursor(CursorStyle::Arrow)
            .bg(theme::card())
            .rounded(z(14.))
            .border_1()
            .border_color(theme::line())
            .shadow(vec![BoxShadow {
                color: gpui::black().opacity(if picked { 0.18 } else { 0.08 }),
                offset: point(px(0.), z(4.)),
                blur_radius: z(18.),
                spread_radius: px(0.),
                inset: false,
            }])
            .text_size(z(13.))
            .line_height(z(18.))
            .text_color(theme::text())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |d, e, w, cx| d.press_box(id, e, w, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |d, e, w, cx| d.press_box(id, e, w, cx)),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |d, e, w, cx| d.press_box(id, e, w, cx)),
            )
            .child(inside)
            .children(marked);
        Some(one.into_any_element())
    }

    /// The sockets of a box, which lie on its edge and a little beside it.
    pub(super) fn sockets(&self, id: Id, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(node) = self.board.graph.node(id) else {
            return Vec::new();
        };
        let k = self.view.k;
        let all = [
            (Socket::Out, "out"),
            (Socket::Words, "words"),
            (Socket::Pictures, "pictures"),
        ];
        let each = all.into_iter().filter_map(|(socket, name)| {
            let (x, y) = self.view.screen(layout::socket(&self.board, node, socket)?);
            let color = match socket {
                Socket::Out => self.color(id),
                Socket::Words => theme::words(),
                Socket::Pictures => theme::accent(),
            };
            let full = match socket {
                Socket::Out => self.board.graph.links.iter().any(|l| l.from == id),
                Socket::Words => !self.board.graph.words(id).is_empty(),
                Socket::Pictures => !self.board.graph.references(id).is_empty(),
            };
            let (far, own) = (NEAR * k, 5.5 * k);
            let dot = div()
                .size(px(2. * own))
                .rounded_full()
                .border(px((1.8 * k).max(1.)))
                .border_color(color)
                .bg(if full { color } else { theme::card() });
            let around = div()
                .id((name, id))
                .group("socket")
                .absolute()
                .left(px(x - far))
                .top(px(y - far))
                .size(px(2. * far))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .block_mouse_except_scroll()
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.bg(color.opacity(0.18)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |d, e, _, cx| d.press_socket(id, socket, e, cx)),
                )
                .child(dot);
            Some(around.into_any_element())
        });
        each.collect()
    }

    fn head(&self, picture: &'static str, color: Hsla, name: &'static str) -> gpui::Div {
        let k = self.view.k;
        let z = |v: f32| px(v * k);
        div()
            .h(z(HEAD))
            .flex_none()
            .pl(z(PAD))
            .pr(z(PAD))
            .flex()
            .items_center()
            .gap(z(7.))
            .child(icon(picture, z(15.), color))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
            .child(div().flex_1())
    }

    fn text_field(&self, id: Id, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |d, _, _, cx| d.press_text(id, cx)),
            )
            .children(self.fields.get(&id).cloned())
    }

    fn words_inside(&self, id: Id, cx: &mut Context<Self>) -> AnyElement {
        let k = self.view.k;
        let z = |v: f32| px(v * k);
        let edge = div()
            .id(("edge", id))
            .absolute()
            .right_0()
            .bottom_0()
            .size(z(18.))
            .cursor(CursorStyle::ResizeUpLeftDownRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |d, e, _, cx| d.press_edge(id, e, cx)),
            )
            .child(
                div()
                    .absolute()
                    .right(z(5.))
                    .bottom(z(5.))
                    .size(z(7.))
                    .border_r(px(1.5))
                    .border_b(px(1.5))
                    .border_color(theme::pale()),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.head(icons::WORDS, theme::words(), "提示词"))
            .child(
                self.text_field(id, cx)
                    .flex_1()
                    .min_h_0()
                    .mx(z(PAD))
                    .mb(z(PAD)),
            )
            .child(edge)
            .into_any_element()
    }

    /// The picture itself, or what is in its place.
    fn frame(&self, high: f32) -> gpui::Div {
        let k = self.view.k;
        div()
            .relative()
            .flex_none()
            .h(px(high * k))
            .mx(px(PAD * k))
            .rounded(px(8. * k))
            .overflow_hidden()
            .bg(theme::well())
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(6. * k))
            .text_color(theme::faint())
            .text_size(px(12. * k))
    }

    fn picture_inside(
        &self,
        id: Id,
        given: &Given,
        seen: Seen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let k = self.view.k;
        let z = |v: f32| px(v * k);
        let high = self.board.graph.node(id);
        let high = high.map_or(0., |n| layout::picture(&self.board, n));
        let frame = self.frame(high).id(("given", id));
        let frame = match seen.own {
            Some(Shown::There(image)) => frame
                .child(
                    img(image)
                        .size_full()
                        .rounded(z(8.))
                        .object_fit(ObjectFit::Contain),
                )
                .on_click(cx.listener(move |d, e: &gpui::ClickEvent, _, cx| {
                    if e.click_count() == 2 {
                        d.enlarge(id, cx);
                    }
                })),
            Some(Shown::Reading) => frame,
            Some(Shown::Bad) => frame.child("这张图读不了，换一张"),
            None => frame
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.bg(theme::hover()))
                .on_click(cx.listener(move |d, e: &gpui::ClickEvent, _, cx| {
                    // Not at the end of moving the box.
                    if still(e) {
                        d.choose_files(id, cx);
                    }
                }))
                .child(icon(icons::ADD, z(20.), theme::faint()))
                .child("点这里选图，或拖进来"),
        };
        let name = match given.file {
            Some(_) => given.name.clone(),
            None => "PNG、JPG、WebP，最多 15 MB".to_string(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.head(icons::PICTURE, theme::accent(), "图片"))
            .child(frame)
            .child(
                div()
                    .h(z(NAME))
                    .mt(z(4.))
                    .mx(z(PAD))
                    .w(z(PICTURE - 2. * PAD))
                    .text_size(z(11.5))
                    .text_color(theme::faint())
                    .truncate()
                    .child(name),
            )
            .into_any_element()
    }

    fn draw_inside(&self, id: Id, draw: &Draw, seen: Seen, cx: &mut Context<Self>) -> AnyElement {
        let k = self.view.k;
        let z = |v: f32| px(v * k);
        let made = self.board.results.get(&id).filter(|r| !r.all.is_empty());
        let busy = self.queue.busy(&self.path, id);
        let old = made.is_some() && busy.is_none() && !self.board.right(id);
        let head = self.head(icons::DRAW, theme::accent(), "生成");
        let head = head.children(old.then(|| {
            div()
                .px(z(7.))
                .rounded(z(7.))
                .bg(theme::accent().opacity(0.13))
                .text_color(theme::accent())
                .text_size(z(11.))
                .child("改过，还没重画")
        }));
        let label = |text: &'static str| {
            div()
                .pl(z(PAD + 2.))
                .text_size(z(12.))
                .text_color(theme::faint())
                .child(text)
        };
        let first = div()
            .h(z(ROWS[0]))
            .flex()
            .items_center()
            .justify_between()
            .child(label("提示词"))
            .child(label("图片").pl_0().pr(z(PAD + 2.)));
        let thumbs = seen.into.into_iter().enumerate().map(|(n, (from, shown))| {
            let thumb = div()
                .id(("into", (u64::from(id) << 32 | u64::from(from)) as usize))
                .size(z(24.))
                .rounded(z(5.))
                .overflow_hidden()
                .bg(theme::well())
                .border(px(if n == 0 { 1.5 } else { 1. }))
                .border_color(if n == 0 {
                    theme::accent()
                } else {
                    theme::line()
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
            let thumb = match n {
                0 => thumb,
                _ => thumb
                    .cursor(CursorStyle::PointingHand)
                    .on_click(cx.listener(move |d, _, _, cx| {
                        d.keep(cx);
                        d.board.graph.put_first(from, id);
                        d.changed(cx);
                        d.say("改这张为主图：别的图只作参考", cx);
                    })),
            };
            match shown {
                Some(Shown::There(image)) => thumb.child(
                    img(image)
                        .size_full()
                        .rounded(z(4.))
                        .object_fit(ObjectFit::Cover),
                ),
                _ => thumb,
            }
        });
        let second = div()
            .h(z(ROWS[1]))
            .flex()
            .items_center()
            .gap(z(5.))
            .child(label("参考图").mr(z(3.)))
            .children(thumbs);

        let high = self.board.graph.node(id);
        let high = high.map_or(0., |n| layout::picture(&self.board, n));
        let text = self
            .text_field(id, cx)
            .flex_none()
            .h(z(TEXT))
            .mx(z(PAD))
            .mt(z(GAP))
            .px(z(9.))
            .py(z(7.))
            .rounded(z(8.))
            .bg(theme::well());
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(head)
            .child(first)
            .child(second)
            .child(div().h(z(4.)))
            .child(self.result(id, high, seen.own, made, busy, cx))
            .child(text)
            .child(self.chips(id, draw, cx))
            .child(self.foot(id, draw, made.is_some(), cx))
            .into_any_element()
    }

    /// The picture made, with what is going on.
    fn result(
        &self,
        id: Id,
        high: f32,
        own: Option<Shown>,
        made: Option<&Results>,
        busy: Option<crate::canvas::queue::Busy>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let k = self.view.k;
        let z = |v: f32| px(v * k);
        let failed = self.failed.get(&(self.path.clone(), id));
        let frame = self.frame(high).id(("result", id));
        let there = matches!(own, Some(Shown::There(_)));
        let frame = match own {
            Some(Shown::There(image)) => frame
                .child(
                    img(image)
                        .size_full()
                        .rounded(z(8.))
                        .object_fit(ObjectFit::Contain),
                )
                .on_click(cx.listener(move |d, e: &gpui::ClickEvent, _, cx| {
                    if e.click_count() == 2 {
                        d.enlarge(id, cx);
                    }
                })),
            Some(Shown::Bad) => frame.child("这张图的存档读不了"),
            None if busy.is_none() && failed.is_none() => frame
                .child(icon(icons::DRAW, z(20.), theme::pale()))
                .child("画好的图会在这里"),
            _ => frame,
        };
        let note = |color: Hsla, text: String| {
            let note = div().text_size(z(12.)).text_color(color).child(text);
            match there {
                // On the picture, which stays in sight.
                true => note
                    .absolute()
                    .left(z(8.))
                    .bottom(z(8.))
                    .max_w(z(DRAW - 2. * PAD - 16.))
                    .px(z(8.))
                    .py(z(4.))
                    .rounded(z(7.))
                    .bg(theme::card())
                    .into_any_element(),
                false => note
                    .px(z(14.))
                    .text_center()
                    .line_clamp(5)
                    .into_any_element(),
            }
        };
        let note = match (busy, failed) {
            (Some(busy), _) => Some(note(theme::text(), self.goes(id, busy))),
            (None, Some(why)) => Some(note(theme::danger(), why.clone())),
            _ => None,
        };
        let turn = |on: bool, data| {
            div()
                .id((if on { "next" } else { "before" }, id))
                .size(z(20.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(z(6.))
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.bg(theme::hover()))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |d, _, _, cx| d.turn(id, on, cx)))
                .child(icon(data, z(13.), theme::text()))
        };
        let versions = made.filter(|r| r.all.len() > 1).map(|r| {
            div()
                .absolute()
                .right(z(8.))
                .top(z(8.))
                .h(z(24.))
                .px(z(2.))
                .flex()
                .items_center()
                .rounded(z(8.))
                .bg(theme::card())
                .text_color(theme::text())
                .text_size(z(11.5))
                .child(turn(false, icons::LEFT))
                .child(format!("{}/{}", r.at + 1, r.all.len()))
                .child(turn(true, icons::RIGHT))
        });
        frame.children(note).children(versions).into_any_element()
    }

    fn goes(&self, id: Id, busy: crate::canvas::queue::Busy) -> String {
        let since = self.since.get(&(self.path.clone(), id));
        let seconds = since.map_or(0, |s| s.elapsed().as_secs());
        let all = busy.asked + busy.queued + usize::from(busy.waits.is_some());
        let left = match all {
            0 | 1 => String::new(),
            n => format!("，还有 {n} 张"),
        };
        match busy {
            b if b.asked > 0 => format!("正在画… {seconds} 秒{left}"),
            b if b.waits.is_some() => {
                format!(
                    "每分钟上限满了，{} 秒后自动再试{left}",
                    b.waits.unwrap_or(0)
                )
            }
            _ => "排队中".into(),
        }
    }

    fn chips(&self, id: Id, draw: &Draw, cx: &mut Context<Self>) -> AnyElement {
        let k = self.view.k;
        let z = |v: f32| px(v * k);
        let chip = |name: &'static str, text: String, card: Card| {
            div()
                .id((name, id))
                .h(z(CHIPS))
                .pl(z(8.))
                .pr(z(5.))
                .flex()
                .items_center()
                .gap(z(2.))
                .rounded(z(8.))
                .bg(theme::well())
                .hover(|s| s.bg(theme::hover()))
                .cursor(CursorStyle::PointingHand)
                .text_size(z(12.))
                .whitespace_nowrap()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |d, e: &gpui::ClickEvent, _, cx| {
                    d.pick(id);
                    d.card = Some((card.clone(), e.position()));
                    cx.notify();
                }))
                .child(text)
                .child(icon(icons::DOWN, z(12.), theme::faint()))
        };
        let quality = draw.qualities().iter().find(|q| q.0 == draw.quality);
        let quality = quality.map_or("", |q| q.1);
        let quality = match draw.lane {
            Lane::Gemini => quality.to_string(),
            _ => format!("质量{quality}"),
        };
        let shape = match draw.shape().label {
            "自动" => "形状自动".to_string(),
            label => label.to_string(),
        };
        div()
            .mt(z(GAP))
            .mx(z(PAD))
            .h(z(CHIPS))
            .flex()
            .gap(z(5.))
            .child(chip(
                "model",
                draw.model_name().to_string(),
                Card::Model(id),
            ))
            .child(chip("shape", shape, Card::Shape(id)))
            .child(chip("quality", quality, Card::Quality(id)))
            .child(chip("count", format!("{} 张", draw.count), Card::Count(id)))
            .into_any_element()
    }

    /// What it costs, and the button.
    fn foot(&self, id: Id, draw: &Draw, again: bool, cx: &mut Context<Self>) -> AnyElement {
        let k = self.view.k;
        let z = |v: f32| px(v * k);
        let pays = self.can_pay(draw.lane);
        let count = self.count(&self.plan(id));
        let cost = match (pays, draw.lane) {
            (false, Lane::Account) => "还没登录 ChatGPT".to_string(),
            (false, Lane::Key) => "还没填 OpenAI 密钥".to_string(),
            (false, Lane::Gemini) => "还没填 Gemini 密钥".to_string(),
            (_, Lane::Account) => "算进订阅用量".to_string(),
            (_, Lane::Key) => "按 OpenAI 价格计费".to_string(),
            (_, Lane::Gemini) => match api::price(&draw.params()) {
                Some(each) => format!("每张约 US${each:.3}"),
                None => "按 Google 价格计费".to_string(),
            },
        };
        let name = match (pays, draw.lane) {
            (false, Lane::Account) => "去登录".to_string(),
            (false, _) => "去填密钥".to_string(),
            _ if count > draw.count => format!("连前面一起画 {count} 张"),
            _ if again => format!("再画 {count} 张"),
            _ => format!("生成 {count} 张"),
        };
        // One that has its picture asks for nothing.
        let calm = pays && self.board.right(id);
        let (back, over, color) = match calm {
            true => (theme::well(), theme::hover(), theme::text()),
            false => (theme::accent(), theme::accent_over(), gpui::white()),
        };
        let button = div()
            .id(("draw", id))
            .h(z(FOOT))
            .px(z(14.))
            .flex()
            .items_center()
            .rounded(z(9.))
            .bg(back)
            .hover(|s| s.bg(over))
            .cursor(CursorStyle::PointingHand)
            .text_color(color)
            .font_weight(FontWeight::SEMIBOLD)
            .whitespace_nowrap()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |d, _, window, cx| {
                d.pick(id);
                if pays {
                    d.draw(id, window, cx);
                } else {
                    d.go_to_panel(cx);
                }
            }))
            .child(name);
        div()
            .mt(z(GAP))
            .mx(z(PAD))
            .h(z(FOOT))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(z(11.5))
                    .text_color(if pays {
                        theme::faint()
                    } else {
                        theme::danger()
                    })
                    .child(cost),
            )
            .child(button)
            .into_any_element()
    }

    pub(super) fn enlarge(&mut self, id: Id, cx: &mut Context<Self>) {
        if self.board.picture(id).is_some() {
            self.large = Some(id);
            self.card = None;
            self.hold = None;
            cx.notify();
        }
    }

    /// Dots, links, the frame somebody pulls, and the ear for the mouse while it holds something.
    pub(super) fn ground(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (lines, me) = (self.lines(), cx.entity());
        let frame = match &self.hold {
            Some(Hold::Frame { from, to, .. }) => {
                Some((self.view.screen(*from), self.view.screen(*to)))
            }
            _ => None,
        };
        let holds = self.hold.is_some();
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                lines.dots(bounds, window);
                lines.paint(window);
                if let Some((a, b)) = frame {
                    let area = Area::between(a, b);
                    let around = Bounds::new(at((area.x, area.y)), size(px(area.w), px(area.h)));
                    let color = theme::accent();
                    window.paint_quad(fill(around, color.opacity(0.08)));
                    window.paint_quad(gpui::outline(around, color, BorderStyle::Solid));
                }
                if holds {
                    let mover = me.clone();
                    window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx: &mut App| {
                        if phase.capture() {
                            mover.update(cx, |d, cx| d.drag(e, cx));
                        }
                    });
                    window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx: &mut App| {
                        if phase.capture() {
                            me.update(cx, |d, cx| d.release(e.position, Some(window), cx));
                        }
                    });
                }
            },
        )
        .absolute()
        .size_full()
    }

    pub(super) fn over_all(&self) -> Option<impl IntoElement> {
        let wire = self.wire()?;
        let on = canvas(
            |_, _, _| (),
            move |_, _, window: &mut Window, _: &mut App| wire.paint(window),
        );
        Some(on.absolute().size_full())
    }
}

impl Lines {
    fn dots(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let mut each = DOTS;
        // From far away there are fewer of them.
        while each * self.view.k < 18. {
            each *= 2.;
        }
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let step = each * self.view.k;
        let first = |v: f32| (-(v * self.view.k)).rem_euclid(step);
        let (color, side) = (theme::dots(), (1.6 * self.view.k).clamp(1.2, 2.4));
        let mut y = first(self.view.y);
        while y < h {
            let mut x = first(self.view.x);
            while x < w {
                let dot = Bounds::new(at((x - side / 2., y - side / 2.)), size(px(side), px(side)));
                window.paint_quad(fill(dot, color).corner_radii(px(side / 2.)));
                x += step;
            }
            y += step;
        }
    }

    fn paint(&self, window: &mut Window) {
        for (ends, color, strong) in &self.links {
            let [a, b] = ends.map(|e| self.view.screen(e));
            let [c, d] = layout::bend(*ends).map(|e| self.view.screen(e));
            let wide = if *strong { 3. } else { 2.2 } * self.view.k.max(0.45);
            let mut path = PathBuilder::stroke(px(wide));
            path.move_to(at(a));
            path.cubic_bezier_to(at(b), at(c), at(d));
            if let Ok(path) = path.build() {
                window.paint_path(path, *color);
            }
        }
    }
}

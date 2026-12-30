//! What lies on the canvas: the buttons at its edges, the cards that open, and what is shown over all.

use gpui::{
    anchored, deferred, div, img, px, AnyElement, BoxShadow, CursorStyle, ExternalPaths,
    FontWeight, Hsla, MouseButton, ObjectFit, Stateful,
};

use super::boxes::{icon, Seen};
use super::shown::{Shown, LARGE, SMALL};
use super::*;
use crate::api::{self, Shape};
use crate::canvas::graph::{MAX_COUNT, OFFERED};
use crate::canvas::icons;

fn shadow() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: gpui::black().opacity(0.14),
        offset: gpui::point(px(0.), px(4.)),
        blur_radius: px(20.),
        spread_radius: px(0.),
        inset: false,
    }]
}

/// A row of buttons on the canvas.
fn bar() -> gpui::Div {
    div()
        .h(px(40.))
        .px(px(5.))
        .flex()
        .items_center()
        .gap(px(2.))
        .rounded(px(12.))
        .bg(theme::card())
        .border_1()
        .border_color(theme::line())
        .shadow(shadow())
        .occlude()
}

fn button(id: &'static str) -> Stateful<gpui::Div> {
    plain(id, theme::hover())
}

/// `over` is behind it when the mouse is.
fn plain(id: &'static str, over: Hsla) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(30.))
        .px(px(9.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(8.))
        .cursor(CursorStyle::PointingHand)
        .hover(|s| s.bg(over))
}

fn split() -> gpui::Div {
    div().w(px(1.)).h(px(18.)).mx(px(3.)).bg(theme::line())
}

fn strong(id: &'static str, text: String) -> Stateful<gpui::Div> {
    plain(id, theme::accent_over())
        .px(px(14.))
        .bg(theme::accent())
        .text_color(gpui::white())
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

type Doing = Box<dyn Fn(&mut Desk, &mut Window, &mut Context<Desk>)>;

/// A row of a card.
struct Row {
    name: SharedString,
    /// On the right.
    note: SharedString,
    picture: Option<&'static str>,
    color: Hsla,
    /// It is the one that is in use.
    now: bool,
    does: Doing,
}

fn row(
    name: impl Into<SharedString>,
    does: impl Fn(&mut Desk, &mut Window, &mut Context<Desk>) + 'static,
) -> Row {
    Row {
        name: name.into(),
        note: SharedString::default(),
        picture: None,
        color: theme::text(),
        now: false,
        does: Box::new(does),
    }
}

impl Row {
    fn note(self, note: impl Into<SharedString>) -> Row {
        Row {
            note: note.into(),
            ..self
        }
    }

    fn picture(self, data: &'static str, color: Hsla) -> Row {
        let picture = Some(data);
        Row {
            picture,
            color,
            ..self
        }
    }

    fn now(self, now: bool) -> Row {
        Row { now, ..self }
    }
}

impl Desk {
    fn top(&self, cx: &mut Context<Self>) -> AnyElement {
        let title = self.board.graph.title();
        let title = title.unwrap_or_else(|| "空画布".into());
        let boards = button("boards")
            .on_click(cx.listener(|d, _, _, cx| {
                d.save(cx);
                let all = d.book().list();
                let card = Card::Boards { all, sure: false };
                d.card = Some((card, gpui::point(px(16.), px(62.))));
                cx.notify();
            }))
            .child(
                div()
                    .max_w(px(220.))
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(icon(icons::DOWN, px(14.), theme::faint()));
        let step = |id, data, back: bool, can: bool| {
            let color = if can { theme::text() } else { theme::pale() };
            button(id)
                .px(px(7.))
                .on_click(cx.listener(move |d, _, _, cx| d.step(back, cx)))
                .child(icon(data, px(16.), color))
        };
        let left = bar()
            .child(boards)
            .child(split())
            .child(step("undo", icons::UNDO, true, !self.before.is_empty()))
            .child(step("redo", icons::REDO, false, !self.after.is_empty()));
        let count = self.count(&self.plan_all());
        let going = self.queue.len();
        let right = (count > 0 || going > 0).then(|| {
            bar()
                .children((going > 0).then(|| {
                    div()
                        .px(px(9.))
                        .text_color(theme::faint())
                        .child(format!("还有 {going} 张在画"))
                }))
                .children(self.queue.can_stop().then(|| {
                    button("stop")
                        .on_click(cx.listener(|d, _, _, cx| d.stop(cx)))
                        .child(icon(icons::STOP, px(14.), theme::text()))
                        .child("停止排队的")
                }))
                .children((count > 0).then(|| {
                    strong("all", format!("全部生成 {count} 张"))
                        .on_click(cx.listener(|d, _, _, cx| d.draw_all(cx)))
                }))
        });
        div()
            .absolute()
            .top(px(16.))
            .left(px(16.))
            .right(px(16.))
            .flex()
            .justify_between()
            .child(left)
            .children(right)
            .into_any_element()
    }

    fn bottom(&self, cx: &mut Context<Self>) -> AnyElement {
        let add = |id, data, color, name: &'static str, kind: fn(&Desk) -> Kind| {
            button(id)
                .on_click(cx.listener(move |d, _, window, cx| {
                    let kind = kind(d);
                    d.add_here(kind, window, cx);
                }))
                .child(icon(data, px(16.), color))
                .child(name)
        };
        let words = add(
            "add_words",
            icons::WORDS,
            theme::words(),
            "提示词",
            |_| Desk::new_words(),
        );
        let picture = add(
            "add_picture",
            icons::PICTURE,
            theme::accent(),
            "图片",
            |_| Kind::Picture(Given::default()),
        );
        let draw = add("add_draw", icons::DRAW, theme::accent(), "生成", |d| {
            Kind::Draw(d.usual())
        });
        let small = |id, data| {
            button(id)
                .px(px(7.))
                .child(icon(data, px(16.), theme::text()))
        };
        let zoom = format!("{:.0}%", self.view.k * 100.);
        let row = bar()
            .child(
                div()
                    .pl(px(8.))
                    .pr(px(2.))
                    .text_color(theme::faint())
                    .child("加节点"),
            )
            .child(words)
            .child(picture)
            .child(draw)
            .child(split())
            .child(small("less", icons::LESS).on_click(cx.listener(|d, _, _, cx| d.zoom(0.8, cx))))
            .child(
                button("zoom")
                    .px(px(2.))
                    .w(px(44.))
                    .justify_center()
                    .on_click(cx.listener(|d, _, _, cx| {
                        let k = d.view.k;
                        d.zoom(1. / k, cx);
                    }))
                    .child(zoom),
            )
            .child(small("more", icons::ADD).on_click(cx.listener(|d, _, _, cx| d.zoom(1.25, cx))))
            .child(small("fit", icons::FIT).on_click(cx.listener(|d, _, _, cx| d.fit_all(cx))));
        div()
            .absolute()
            .bottom(px(18.))
            .left_0()
            .right_0()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.))
            .children((!self.said.is_empty()).then(|| {
                div()
                    .max_w(px(560.))
                    .px(px(14.))
                    .py(px(8.))
                    .rounded(px(10.))
                    .bg(theme::text())
                    .text_color(theme::card())
                    .child(self.said.clone())
            }))
            .child(row)
            .into_any_element()
    }

    fn hint(&self) -> Option<AnyElement> {
        self.board.graph.nodes.is_empty().then(|| {
            div()
                .absolute()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .text_color(theme::faint())
                .child(
                    div()
                        .text_size(px(17.))
                        .text_color(theme::text())
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("空画布"),
                )
                .child("双击空白处加节点，或把图片拖进来")
                .child("从节点边上的圆点拉线，就能接到下一个")
                .into_any_element()
        })
    }

    fn rows(&self, card: &Card) -> (Vec<Row>, f32) {
        match card {
            Card::Boards { all, sure } => {
                let mut rows: Vec<Row> = Vec::new();
                for listed in all {
                    let path = listed.path.clone();
                    let now = path == self.path;
                    let title = listed.title.clone();
                    rows.push(row(title, move |d, _, cx| d.open(&path, cx)).now(now));
                }
                let new = row("新建画布", |d, _, cx| d.new_board(cx));
                rows.push(new.picture(icons::ADD, theme::text()));
                let sure = *sure;
                let name = if sure {
                    "再按一次就删除，不能恢复"
                } else {
                    "删除当前画布"
                };
                let delete = row(name, move |d, _, cx| {
                    if sure {
                        return d.delete_board(cx);
                    }
                    if let Some((Card::Boards { sure, .. }, _)) = &mut d.card {
                        *sure = true;
                    }
                    cx.notify();
                });
                rows.push(delete.picture(icons::CLOSE, theme::danger()));
                (rows, 280.)
            }
            Card::Add { at, with } => (self.add_rows(*at, *with), 250.),
            Card::Box(id) => (self.box_rows(*id), 220.),
            Card::Model(id) => {
                let id = *id;
                let draw = self.board.graph.draw(id);
                let rows = OFFERED.iter().map(|(lane, model, name)| {
                    let mut one = draw.cloned().unwrap_or_default();
                    one.take_model(*lane, model);
                    let note = match (self.can_pay(*lane), lane) {
                        (false, Lane::Account) => "还没登录".to_string(),
                        (false, _) => "还没填密钥".to_string(),
                        (_, Lane::Account) => "算进订阅用量".to_string(),
                        (_, Lane::Key) => "按 OpenAI 计费".to_string(),
                        (_, Lane::Gemini) => match api::price(&one.params()) {
                            Some(each) => format!("约 US${each:.3}/张"),
                            None => "按 Google 计费".to_string(),
                        },
                    };
                    let now = draw.is_some_and(|d| d.model == *model && d.lane == *lane);
                    let does = move |d: &mut Desk, _: &mut Window, cx: &mut Context<Desk>| {
                        d.set(id, |draw| draw.take_model(*lane, model), cx);
                    };
                    row(*name, does).note(note).now(now)
                });
                (rows.collect(), 280.)
            }
            Card::Shape(id) => {
                let id = *id;
                let draw = self.board.graph.draw(id);
                let shapes: &'static [Shape] = draw.map_or(&[], |d| api::shapes(d.lane));
                let rows = shapes.iter().map(|shape| {
                    let now = draw.is_some_and(|d| d.shape().ratio == shape.ratio);
                    row(shape.label, move |d, _, cx| {
                        d.set(id, |draw| draw.shape = shape.ratio.into(), cx);
                    })
                    .now(now)
                });
                (rows.collect(), 160.)
            }
            Card::Quality(id) => {
                let id = *id;
                let draw = self.board.graph.draw(id);
                let all = draw.map_or(&[][..], Draw::qualities);
                let rows = all.iter().map(|(quality, name)| {
                    let now = draw.is_some_and(|d| d.quality == *quality);
                    row(*name, move |d, _, cx| {
                        d.set(id, |draw| draw.quality = (*quality).into(), cx);
                    })
                    .now(now)
                });
                (rows.collect(), 140.)
            }
            Card::Count(id) => {
                let id = *id;
                let has = self.board.graph.draw(id).map_or(1, |d| d.count);
                let rows = (1..=MAX_COUNT).map(|n| {
                    row(format!("一次 {n} 张"), move |d, _, cx| {
                        d.set(id, |draw| draw.count = n, cx);
                    })
                    .now(n == has)
                });
                (rows.collect(), 140.)
            }
        }
    }

    fn add_rows(&self, at: (f32, f32), with: Option<(Id, Socket)>) -> Vec<Row> {
        type Made = fn(&Desk) -> Kind;
        let one = |name, note, data, color, kind: Made| {
            row(name, move |d: &mut Desk, window, cx| {
                d.card = None;
                let kind = kind(d);
                let at = match with {
                    Some((id, _)) => d.left_of(id, at, true, Desk::size_of(&kind)),
                    None => at,
                };
                d.add(kind, at, with, window, cx);
            })
            .note(note)
            .picture(data, color)
        };
        let words = one(
            "提示词",
            "可以接到好几个生成",
            icons::WORDS,
            theme::words(),
            |_| Desk::new_words(),
        );
        let picture = one(
            "图片",
            "拿来改或作参考",
            icons::PICTURE,
            theme::accent(),
            |_| Kind::Picture(Given::default()),
        );
        let draw = one(
            "生成",
            "画一张新的",
            icons::DRAW,
            theme::accent(),
            |d| Kind::Draw(d.usual()),
        );
        match with {
            Some(_) => vec![picture, draw],
            None => vec![words, picture, draw],
        }
    }

    fn box_rows(&self, id: Id) -> Vec<Row> {
        let mut rows = Vec::new();
        let picture = self.board.picture(id).is_some();
        let made = self.made(id);
        if picture {
            rows.push(row("看大图", move |d, _, cx| d.enlarge(id, cx)).note("双击"));
            rows.push(row("从这张继续改", move |d, w, cx| {
                d.card = None;
                d.go_on(id, w, cx);
            }));
            rows.push(row("复制图片", move |d, _, cx| d.copy_picture(id, cx)).note("Ctrl+C"));
        }
        if made.is_some() {
            let there = made
                .and_then(|m| m.path.as_ref())
                .is_some_and(|p| p.is_file());
            rows.push(match there {
                true => row("打开所在文件夹", move |d, _, cx| d.show_file(id, cx)),
                false => row("存到下载", move |d, _, cx| d.save_again(id, cx)),
            });
        }
        let node = self.board.graph.node(id);
        if let Some(Kind::Picture(given)) = node.map(|n| &n.kind) {
            let name = if given.file.is_some() {
                "换一张图"
            } else {
                "选图片"
            };
            rows.push(row(name, move |d, _, cx| d.choose_files(id, cx)));
        }
        let double = row("复制一份节点", |d, _, cx| {
            d.card = None;
            d.double(cx);
        });
        rows.push(double.note("Ctrl+D"));
        let mut delete = row("删除", |d, _, cx| {
            d.card = None;
            d.remove(cx);
        });
        delete.color = theme::danger();
        rows.push(delete.note("Delete"));
        rows
    }

    fn card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (card, place) = self.card.as_ref()?;
        let (rows, wide) = self.rows(card);
        let rows = rows.into_iter().enumerate().map(|(n, one)| {
            let does = one.does;
            div()
                .id(("row", n))
                .h(px(32.))
                .flex_none()
                .px(px(9.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(7.))
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.bg(theme::hover()))
                .on_click(cx.listener(move |d, _, window, cx| does(d, window, cx)))
                .children(one.picture.map(|data| icon(data, px(15.), one.color)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(match one.picture {
                            // Only the picture has the colour, unless it warns.
                            Some(_) if one.color != theme::danger() => theme::text(),
                            _ => one.color,
                        })
                        .child(one.name),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme::faint())
                        .child(one.note),
                )
                .children(
                    one.now
                        .then(|| icon(icons::CHECK, px(14.), theme::accent())),
                )
        });
        let list = div()
            .id("card")
            .w(px(wide))
            .max_h(px((self.room.1 - 90.).max(120.)))
            .overflow_y_scroll()
            .p(px(5.))
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(theme::card())
            .border_1()
            .border_color(theme::line())
            .shadow(shadow())
            .occlude()
            .on_mouse_down_out(cx.listener(|d, _, _, cx| {
                d.card = None;
                cx.notify();
            }))
            .children(rows);
        let place = anchored()
            .position(*place)
            .snap_to_window_with_margin(px(8.))
            .child(list);
        Some(deferred(place).with_priority(1).into_any_element())
    }

    /// A picture over all of the window.
    fn large(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.large?;
        let name = self.board.picture(id)?.to_string();
        let shown = match self.picture(&name, LARGE, cx) {
            // As long as it is read, the small one is there.
            Shown::Reading => self.picture(&name, SMALL, cx),
            shown => shown,
        };
        let of = self.board.results.get(&id).filter(|r| r.all.len() > 1);
        let versions = of.map(|r| (r.at + 1, r.all.len()));
        let (prompt, size) = match self.made(id) {
            Some(m) => (m.origin.prompt.clone(), m.size),
            None => match self.board.graph.node(id).map(|n| &n.kind) {
                Some(Kind::Picture(given)) => (given.name.clone(), given.size),
                _ => return None,
            },
        };
        let white = gpui::white();
        let small = |id: &'static str| plain(id, gpui::white().opacity(0.16)).text_color(white);
        let picture = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .mt(px(20.))
            .mb(px(12.));
        let picture = match shown {
            Shown::There(image) => picture.child(
                img(image)
                    .absolute()
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            ),
            _ => picture,
        };
        let made = self.made(id).is_some();
        let row = div()
            .pb(px(18.))
            .flex()
            .items_center()
            .gap(px(4.))
            .children(versions.map(|(n, all)| {
                div()
                    .flex()
                    .items_center()
                    .child(
                        small("large_before")
                            .on_click(cx.listener(move |d, _, _, cx| d.turn(id, false, cx)))
                            .child(icon(icons::LEFT, px(16.), white)),
                    )
                    .child(format!("{n}/{all}"))
                    .child(
                        small("large_next")
                            .on_click(cx.listener(move |d, _, _, cx| d.turn(id, true, cx)))
                            .child(icon(icons::RIGHT, px(16.), white)),
                    )
            }))
            .child(
                small("large_on")
                    .on_click(cx.listener(move |d, _, window, cx| d.go_on(id, window, cx)))
                    .child("从这张继续改"),
            )
            .child(
                small("large_copy")
                    .on_click(cx.listener(move |d, _, _, cx| d.copy_picture(id, cx)))
                    .child("复制图片"),
            )
            .children(made.then(|| {
                small("large_file")
                    .on_click(cx.listener(move |d, _, _, cx| d.show_file(id, cx)))
                    .child("打开所在文件夹")
            }))
            .child(
                small("large_close")
                    .on_click(cx.listener(|d, _, _, cx| {
                        d.large = None;
                        cx.notify();
                    }))
                    .child("关闭"),
            );
        let all = div()
            .absolute()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .bg(theme::veil())
            .text_color(white)
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|d, _, _, cx| {
                    d.large = None;
                    cx.notify();
                }),
            )
            .child(picture)
            .child(
                div()
                    .max_w(px(760.))
                    .pb(px(8.))
                    .text_center()
                    .line_clamp(2)
                    .child(if self.said.is_empty() {
                        format!("{prompt}　{} × {}", size.0, size.1)
                    } else {
                        self.said.to_string()
                    }),
            )
            .child(row.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()));
        Some(deferred(all).with_priority(2).into_any_element())
    }

    fn question(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.asks {
            return None;
        }
        let going = self.queue.len();
        let card = div()
            .w(px(400.))
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .rounded(px(16.))
            .bg(theme::card())
            .shadow(shadow())
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("还有 {going} 张在画")),
            )
            .child(
                div()
                    .text_color(theme::faint())
                    .child("现在关掉，已经送出的图拿不回来，但可能照样计费。也可以先收起窗口，画完存好后自己关。"),
            )
            .child(
                div()
                    .mt(px(6.))
                    .flex()
                    .justify_end()
                    .gap(px(6.))
                    .child(
                        button("stay")
                            .on_click(cx.listener(|d, _, _, cx| {
                                d.asks = false;
                                cx.notify();
                            }))
                            .child("取消"),
                    )
                    .child(
                        button("now")
                            .text_color(theme::danger())
                            .on_click(cx.listener(|d, _, window, cx| d.leave_now(window, cx)))
                            .child("马上关"),
                    )
                    .child(
                        strong("later", "画完再关".into())
                            .on_click(cx.listener(|d, _, window, cx| d.leave_later(window, cx))),
                    ),
            );
        let all = div()
            .absolute()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::black().opacity(0.35))
            .occlude()
            .child(card);
        Some(deferred(all).with_priority(3).into_any_element())
    }
}

impl Render for Desk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let room = window.viewport_size();
        let room = (f32::from(room.width), f32::from(room.height));
        let other = std::mem::replace(&mut self.room, room) != room;
        // Until somebody looks elsewhere, all of it is in sight, however large the window becomes.
        if self.fit && (other || self.new) {
            self.new = false;
            self.view = View::fit(&self.board, None, self.room);
        }
        let ids = self.in_sight();
        self.make_fields(&ids, window, cx);
        let seen: Vec<(Id, Seen)> = ids.iter().map(|id| (*id, self.look_at(*id, cx))).collect();
        let mut boxes = Vec::new();
        for (id, seen) in seen {
            boxes.extend(self.show_box(id, seen, cx));
            boxes.extend(self.sockets(id, cx));
        }
        let large = self.large(cx);
        self.let_go(window, cx);
        let bars = large.is_none().then(|| [self.top(cx), self.bottom(cx)]);
        let bars = bars.into_iter().flatten();
        let grabs = self.space || matches!(self.hold, Some(Hold::Pan { .. }));
        div()
            .id("desk")
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(theme::desk())
            .font_family("Microsoft YaHei UI")
            .text_size(px(13.))
            .text_color(theme::text())
            .track_focus(&self.focus)
            .cursor(if grabs {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::Arrow
            })
            .on_key_down(cx.listener(Self::key))
            .on_key_up(cx.listener(|d, e, _, cx| d.key_up(e, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::press))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::press))
            .on_scroll(cx.listener(|d, e, _, cx| d.wheel(e, cx)))
            .on_drop(cx.listener(|d, paths: &ExternalPaths, window, cx| {
                d.drop_files(paths, window.mouse_position(), cx);
            }))
            .child(self.ground(cx))
            .children(self.hint())
            .children(boxes)
            .children(self.over_all())
            .children(bars)
            .children(self.card(cx))
            .children(large)
            .children(self.question(cx))
    }
}

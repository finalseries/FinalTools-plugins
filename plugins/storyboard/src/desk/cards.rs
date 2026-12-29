//! What opens where it was asked for: one card at a time, and a press anywhere else closes it.

use gpui::{
    anchored, svg, Anchor, AnyElement, BoxShadow, Div, Entity, FontWeight, SharedString, Stateful,
};

use super::bars::{icon, over, tip};
use super::row::told;
use super::words::Field;
use super::*;
use crate::board::{seconds, LONGEST, RATIOS, SIZES};
use crate::hand::REACH;
use crate::{film, icons, theme};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Card {
    Boards,
    Ratios,
    Size,
    Way,
    Time,
    Words,
    /// What the pen in the hand can be.
    Pen,
    /// What is seen.
    Eye,
    /// How loud all is, and what it is heard and recorded with.
    Out,
    /// What can be done with the shot.
    Shot,
    /// And with its last picture.
    Last,
    /// And with the mark that is picked.
    Mark,
    /// And with the light that it has from an earlier one.
    Lent,
    /// Around the pen, here.
    Ring(Point<Pixels>),
    /// What is said in the shot.
    Voice,
    /// What can be done with a sound of the film.
    Sound(crate::board::Place),
    /// What a sound is that was let go here.
    Dropped(Point<Pixels>),
}

/// The spot of the card itself.
const CARD: &str = "card";
/// How far around the pen the ring is.
const RING: f32 = 104.;
/// How large one of its buttons is.
const ROUND: f32 = 60.;

/// Where they are from its middle, the first at the top.
fn around() -> impl Iterator<Item = (f32, f32)> {
    (0..8).map(|n| {
        let angle = (n as f32 - 2.) * std::f32::consts::FRAC_PI_4;
        (angle.cos() * RING, angle.sin() * RING)
    })
}

type Act = fn(&mut Desk, &mut Context<Desk>);

impl Card {
    /// The spot of what opens it.
    pub fn spot(self) -> &'static str {
        match self {
            Card::Boards => "boards",
            Card::Ratios => "ratios",
            Card::Size => "size",
            Card::Way => "way",
            Card::Time => "time",
            Card::Words => "words",
            Card::Eye => "eye",
            Card::Out => "out",
            Card::Shot => "shot",
            Card::Voice => "voice",
            // They have places of their own.
            Card::Last | Card::Pen | Card::Mark | Card::Lent => "",
            Card::Ring(_) | Card::Sound(_) | Card::Dropped(_) => "",
        }
    }
}

pub(super) fn heading(says: impl Into<SharedString>) -> Div {
    let says = div().px(px(8.)).py(px(5.)).child(says.into());
    says.text_size(px(12.)).text_color(theme::faint())
}

pub(super) fn line() -> Div {
    let line = div().h(px(1.)).my(px(6.)).mx(px(8.)).flex_none();
    line.bg(theme::line())
}

/// A name, and what is set beside it.
fn option(name: &'static str, inside: impl IntoElement) -> Div {
    div()
        .h(px(40.))
        .pl(px(8.))
        .pr(px(4.))
        .gap(px(20.))
        .flex()
        .items_center()
        .justify_between()
        .child(name)
        .child(inside)
}

pub(super) fn well() -> Div {
    let well = div().flex().flex_none().p(px(2.)).rounded(px(9.));
    well.bg(theme::well())
}

impl Desk {
    /// A press closes the card unless it is on it.
    pub(super) fn pressed(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.shut = None;
        let ring = matches!(self.card, Some(Card::Ring(_)));
        let on = self.spots.borrow().get(CARD).is_some_and(|b| {
            let off = at - b.center();
            // Between the buttons of the ring is nothing.
            let near = |(x, y): (f32, f32)| {
                (f32::from(off.x) - x).hypot(f32::from(off.y) - y) <= ROUND / 2.
            };
            if ring {
                around().any(near)
            } else {
                b.contains(&at)
            }
        });
        if self.card.is_some() && !on {
            self.shut = self.card.take();
            cx.notify();
        }
    }

    /// What opens a card, or closes it again.
    pub(super) fn opener(
        &self,
        card: Card,
        says: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let spots = self.spots.clone();
        let spot = card.spot();
        self.button(spot, cx, move |desk, _, _, cx| {
            desk.pause(cx);
            desk.unskim(cx);
            desk.card = (desk.shut != Some(card)).then_some(card);
        })
        .when(self.card == Some(card), |d| d.bg(theme::well()))
        // It would lie on the card, or on what is beside the button.
        .when(self.card != Some(card), |d| d.tooltip(tip(says)))
        .hover(|d| d.bg(theme::hover()))
        .child(told(move |at| {
            spots.borrow_mut().insert(spot, at);
        }))
    }

    /// One of some next to each other.
    pub(super) fn choice(
        &self,
        name: &'static str,
        group: &'static str,
        on: bool,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Context<Desk>) + 'static,
    ) -> Stateful<Div> {
        let id = SharedString::from(format!("{group} {name}"));
        self.button(gpui::ElementId::Name(id), cx, move |desk, _, _, cx| {
            act(desk, cx)
        })
        .h(px(30.))
        .px(px(11.))
        .rounded(px(7.))
        .text_color(if on { theme::text() } else { theme::faint() })
        .when(on, |d| {
            let d = d.bg(theme::chosen()).shadow_sm();
            d.font_weight(FontWeight::MEDIUM)
        })
        .child(name)
    }

    /// Something that is on or off.
    pub(super) fn switch(
        &self,
        name: &'static str,
        on: bool,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Context<Desk>) + 'static,
    ) -> Stateful<Div> {
        let color = if on { theme::text() } else { theme::line() };
        let knob = if on { theme::bar() } else { gpui::white() };
        let pill = div()
            .relative()
            .flex_none()
            .w(px(40.))
            .h(px(24.))
            .rounded_full()
            .bg(color)
            .child(
                div()
                    .absolute()
                    .left(px(if on { 19. } else { 3. }))
                    .top(px(3.))
                    .size(px(18.))
                    .rounded_full()
                    .bg(knob)
                    .shadow_sm(),
            );
        self.button(name, cx, move |desk, _, _, cx| act(desk, cx))
            .justify_between()
            .h(px(40.))
            .px(px(8.))
            .gap(px(40.))
            .rounded(px(10.))
            .hover(|d| d.bg(theme::hover()))
            .child(name)
            .child(pill)
    }

    fn item(
        &self,
        says: impl Into<SharedString>,
        keys: &'static str,
        on: bool,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Context<Desk>) + 'static,
    ) -> Stateful<Div> {
        let says = says.into();
        let id = gpui::ElementId::Name(says.clone());
        self.button(id, cx, move |desk, _, _, cx| {
            desk.card = None;
            act(desk, cx);
        })
        .justify_start()
        .h(px(36.))
        .px(px(12.))
        .gap(px(24.))
        .rounded(px(10.))
        .hover(|d| d.bg(theme::hover()))
        .child(div().flex_1().min_w_0().truncate().child(says))
        .when(on, |d| {
            d.child(icon(icons::CHECK, theme::accent()).size(px(16.)))
        })
        .when(!keys.is_empty(), |d| {
            d.child(div().text_color(theme::pale()).child(keys))
        })
    }

    pub(super) fn card(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let card = self.card?;
        if let Card::Ring(at) = card {
            return Some(self.ring(at, cx));
        }
        let spot = |name| self.spots.borrow().get(name).copied().unwrap_or_default();
        let from = spot(card.spot());
        let below = |by: f32| (from.bottom_left() + point(px(0.), px(by)), Anchor::TopLeft);
        let above = |by: f32| (from.origin - point(px(12.), px(by)), Anchor::BottomLeft);
        let listed = self.skin() == Skin::List;
        let beside = if listed { below(6.) } else { above(8.) };
        let bubble = |d: Div| d.p(px(4.)).rounded(px(14.)).flex();
        let menu = |d: Div| d.p(px(6.)).min_w(px(248.)).flex().flex_col();
        let plain = |d: Div| d.p(px(12.)).flex().flex_col();
        let body = card_body;
        let (inside, (at, anchor)) = match card {
            Card::Boards => (
                menu(body()).w(px(290.)).children(self.boards(cx)),
                below(6.),
            ),
            Card::Ratios => (body().p(px(8.)).flex().children(self.ratios(cx)), below(6.)),
            Card::Size => (plain(body()).child(self.sizes(listed, cx)), beside),
            Card::Way => (plain(body()).child(self.ways(listed, cx)), beside),
            Card::Time => (body().p(px(8.)).child(self.time(window, cx)), beside),
            Card::Words => {
                let boxes = self.boxes(window, cx);
                let boxes = body().p(px(10.)).w(px(520.)).child(boxes);
                (boxes, above(10.))
            }
            Card::Pen => {
                let at = px(self.pen_top() - 10.).min(self.bounds.size.height - px(300.));
                let at = point(px(96.), at.max(px(56.)));
                (
                    plain(body()).children(self.pen_card(cx)),
                    (at, Anchor::TopLeft),
                )
            }
            Card::Eye => {
                let at = point(from.right(), from.top() - px(14.));
                let eye = menu(body()).children(self.eye(cx));
                (eye, (at, Anchor::BottomRight))
            }
            Card::Out => {
                let at = point(from.right(), from.top() - px(14.));
                let out = menu(body()).w(px(320.)).children(self.out_card(cx));
                (out, (at, Anchor::BottomRight))
            }
            Card::Shot => {
                let at = point(from.left(), from.top() - px(8.));
                let anchor = Anchor::BottomLeft;
                (menu(body()).children(self.shot_card(cx)), (at, anchor))
            }
            Card::Last => {
                let stage = self.frame().stage();
                let at = point(px(stage.x + stage.w / 2.), px(stage.y + stage.h - 20.));
                let last = bubble(body()).children(self.last_card(cx));
                (last, (at, Anchor::BottomCenter))
            }
            Card::Mark => {
                let (slot, n) = self.picked?;
                let mark = self.board.picture(slot).marks.get(n)?.clone();
                let a = marks::area(&mark, |note| Self::wide(note, cx));
                let inside = self.mark_card(slot, &mark, cx);
                (bubble(body()).children(inside), self.next_to(a))
            }
            Card::Lent => {
                let (inside, at) = self.lent_card(cx)?;
                (bubble(body()).children(inside), self.next_to(at))
            }
            Card::Voice => {
                let voice = plain(body()).w(px(320.));
                (voice.children(self.voice_card(cx)), beside)
            }
            Card::Sound(place) => {
                let row = self.frame().row();
                let at = point(self.sounds.tapped, px(row.y + 18.));
                let bar = bubble(body()).p(px(6.)).gap(px(8.)).items_center();
                let bar = bar.children(self.sound_card(place, cx)?);
                (bar, (at, Anchor::TopCenter))
            }
            Card::Dropped(at) => {
                let menu = menu(body()).p(px(8.)).children(self.dropped_card(cx)?);
                (menu, (at, Anchor::BottomCenter))
            }
            Card::Ring(_) => return None,
        };
        let spots = self.spots.clone();
        let inside = inside.child(over(&self.solid)).child(told(move |at| {
            spots.borrow_mut().insert(CARD, at);
        }));
        let card = anchored().position(at).anchor(anchor);
        let card = card.snap_to_window_with_margin(px(12.)).child(inside);
        Some(card.into_any_element())
    }

    /// Where a card for something in the picture belongs: below it, or above when there is no room.
    fn next_to(&self, a: Area) -> (Point<Pixels>, Anchor) {
        let at = self.place(Area {
            y: a.y + self.sheet().h / 2.,
            ..a
        });
        let room = px(self.frame().strip().y - 60.);
        if at.bottom() < room {
            let at = point(at.center().x, at.bottom() + px(12.));
            (at, Anchor::TopCenter)
        } else {
            let at = point(at.center().x, at.top().max(px(60.)) - px(12.));
            (at, Anchor::BottomCenter)
        }
    }

    // The board.

    fn boards(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let items: [(&str, &str, Act); 5] = [
            ("新建", "Ctrl+N", |desk, cx| desk.begin_new(cx)),
            ("打开…", "Ctrl+O", |desk, cx| desk.ask_open(cx)),
            ("看示例", "", |desk, cx| desk.show_example(cx)),
            ("另存为…", "Ctrl+Shift+S", |desk, cx| {
                desk.ask_save_as(cx)
            }),
            ("打开所在的文件夹", "", |desk, cx| {
                let folder = desk.path.parent().unwrap_or(&desk.store.folder);
                if folder.is_dir() {
                    cx.open_with_system(folder);
                } else {
                    desk.say("还没有存过分镜，画一笔就会有", cx);
                }
            }),
        ];
        let items = items.map(|(says, keys, act)| self.item(says, keys, false, cx, act));
        let mut all: Vec<_> = items.into_iter().map(|i| i.into_any_element()).collect();
        let recent = file::list(&self.store.folder);
        if !recent.is_empty() {
            all.push(line().into_any_element());
            all.push(heading("最近的分镜").px(px(12.)).into_any_element());
        }
        for (n, path) in recent.into_iter().take(6).enumerate() {
            let on = path == self.path;
            let act = {
                let path = path.clone();
                move |desk: &mut Desk, cx: &mut Context<Desk>| desk.open(&path, cx)
            };
            let item = self.item(name(&path), "", on, cx, act);
            // Its name may be that of one above.
            all.push(div().id(("recent", n)).child(item).into_any_element());
        }
        let kept = match () {
            () if self.alarm => "没有存下来",
            () if self.changes != self.saved => "正在保存…",
            () if self.store.last.as_ref() == Some(&self.path) => "已自动保存",
            () => "画了就会自动保存",
        };
        let kept = heading(kept).px(px(12.));
        let kept = kept.when(self.alarm, |d| d.text_color(theme::danger()));
        all.push(line().into_any_element());
        all.push(kept.into_any_element());
        all
    }

    fn ratios(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let one = |n: usize| {
            let (name, ratio) = RATIOS[n];
            let on = n == self.board.ratio;
            let color = if on { theme::accent() } else { theme::text() };
            let wide = if ratio > 1. { 26. } else { 26. * ratio };
            self.button(name, cx, move |desk, _, _, cx| {
                desk.card = None;
                desk.set_ratio(n, cx);
            })
            .flex_col()
            .justify_end()
            .w(px(62.))
            .h(px(64.))
            .pb(px(6.))
            .gap(px(6.))
            .rounded(px(10.))
            .text_size(px(12.))
            .text_color(color)
            .hover(|d| d.bg(theme::hover()))
            .child(
                div()
                    .w(px(wide))
                    .h(px(wide / ratio))
                    .rounded(px(3.))
                    .border_2()
                    .border_color(color),
            )
            .child(name)
            .into_any_element()
        };
        (0..RATIOS.len()).map(one).collect()
    }

    // The shot.

    fn sizes(&self, slim: bool, cx: &mut Context<Self>) -> Div {
        let shot = self.board.shot(self.slot.shot);
        let all = SIZES.into_iter().zip(icons::PEOPLE);
        let all = all.map(|(name, picture)| {
            let on = shot.size == name;
            let color = if on { theme::accent() } else { theme::faint() };
            let picture = svg().data(picture.as_bytes()).w(px(72.)).h(px(41.));
            self.button(name, cx, move |desk, _, _, cx| {
                desk.card = None;
                desk.edit_shot(cx, |shot| shot.size = if on { "" } else { name });
            })
            .flex_col()
            .gap(px(4.))
            .p(px(6.))
            .rounded(px(10.))
            .text_size(px(12.))
            .text_color(color)
            .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
            .hover(|d| d.bg(theme::hover()))
            .child(
                div()
                    .rounded(px(5.))
                    .overflow_hidden()
                    .bg(theme::well())
                    .child(picture.text_color(color)),
            )
            .child(name)
        });
        let sizes = div().flex().children(all);
        sizes.when(slim, |d| d.flex_wrap().w(px(258.)))
    }

    /// The mouse on one of them shows it in the picture.
    fn way(&self, name: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        let on = self.board.shot(self.slot.shot).way == name;
        self.button(name, cx, move |desk, _, _, cx| {
            desk.card = None;
            desk.edit_shot(cx, |shot| shot.way = if on { "" } else { name });
        })
        .rounded(px(10.))
        .bg(theme::well())
        .text_color(if on { theme::accent() } else { theme::text() })
        .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
        .hover(|d| d.bg(theme::line()))
        .on_hover(cx.listener(move |desk, on: &bool, _, cx| {
            desk.try_way(on.then_some(name), cx);
        }))
    }

    fn ways(&self, slim: bool, cx: &mut Context<Self>) -> Div {
        let plain = ["固定", "推", "拉", "跟", "环绕", "手持"].map(|name| {
            self.way(name, cx)
                .w(px(56.))
                .h(px(42.))
                .text_size(px(13.))
                .child(name)
        });
        let plain = div().flex().flex_wrap().gap(px(4.)).children(plain);
        // Where each of them points to, and where it stands.
        let signs = [icons::UP, icons::BACK, icons::ON, icons::FALL];
        let at = [(48., 0.), (0., 45.), (96., 45.), (48., 90.)];
        let mut pad = |called: &'static str, names: [&'static str; 4]| {
            let ways = names.into_iter().zip(signs).zip(at);
            let ways = ways.map(|((name, sign), (x, y))| {
                let on = self.board.shot(self.slot.shot).way == name;
                let color = if on { theme::accent() } else { theme::text() };
                self.way(name, cx)
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(44.))
                    .h(px(41.))
                    .tooltip(tip(name))
                    .child(icon(sign, color).size(px(20.)))
            });
            let called = div()
                .absolute()
                .left(px(48.))
                .top(px(45.))
                .w(px(44.))
                .h(px(41.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .text_color(theme::faint())
                .child(called);
            div()
                .relative()
                .flex_none()
                .w(px(140.))
                .h(px(131.))
                .child(called)
                .children(ways)
        };
        let turns = pad("摇", ["上摇", "左摇", "右摇", "下摇"]);
        let goes = pad("移", ["升", "左移", "右移", "降"]);
        let all = div().flex().gap(px(18.));
        if slim {
            let pads = div().flex().gap(px(12.)).child(turns).child(goes);
            all.flex_col().w(px(292.)).child(plain).child(pads)
        } else {
            let plain = plain.w(px(116.)).flex_none();
            all.child(plain).child(turns).child(goes)
        }
    }

    fn time(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let time = film::long(self.board.shot(self.slot.shot));
        // The next half of a second.
        let (less, more) = (time.div_ceil(5).saturating_sub(1) * 5, (time / 5 + 1) * 5);
        let step = |data, says, to: u32, cx: &mut Context<Self>| {
            self.button(says, cx, move |desk, _, _, cx| {
                desk.edit_shot(cx, |shot| shot.time = to.clamp(5, LONGEST));
            })
            .size(px(40.))
            .rounded(px(12.))
            .hover(|d| d.bg(theme::hover()))
            .tooltip(tip(says))
            .child(icon(data, theme::text()))
        };
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(step(icons::LESS, "少半秒", less, cx))
            .child(
                self.field(&self.fields.time, 36., window, cx)
                    .w(px(64.))
                    .text_center(),
            )
            .child(div().text_color(theme::faint()).child("秒"))
            .child(step(icons::ADD, "多半秒", more, cx))
    }

    /// A box for text.
    pub(super) fn field(&self, field: &Entity<Field>, tall: f32, window: &Window, cx: &App) -> Div {
        let on = gpui::Focusable::focus_handle(field, cx).is_focused(window);
        let edge = if on {
            theme::accent()
        } else {
            gpui::transparent_black()
        };
        div()
            .h(px(tall))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(10.))
            .border_1()
            .border_color(edge)
            .bg(theme::well())
            .child(field.clone())
    }

    /// What happens in the shot, and what is heard.
    pub(super) fn boxes(&self, window: &Window, cx: &App) -> Div {
        let one = |name: &'static str, field: &Entity<Field>| {
            let name = div()
                .w(px(28.))
                .flex_none()
                .pt(px(9.))
                .text_size(px(12.))
                .text_color(theme::faint())
                .child(name);
            let field = self.field(field, 58., window, cx).flex_1().min_w_0();
            div().flex().gap(px(6.)).child(name).child(field)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(one("画面", &self.fields.act))
            .child(one("声音", &self.fields.say))
    }

    fn shot_card(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let items: [(&str, &str, Act); 5] = [
            ("后面加一格", "Ctrl+Enter", |desk, cx| {
                desk.insert_shot(cx)
            }),
            ("再来一份", "Ctrl+D", |desk, cx| desk.double_shot(cx)),
            ("复制这张图", "Ctrl+C", |desk, cx| {
                desk.copy(give::Taken::Picture(desk.slot), cx)
            }),
            ("把这张图存下来…", "Ctrl+S", |desk, cx| {
                desk.ask_save_picture(give::Taken::Picture(desk.slot), cx)
            }),
            ("删掉这一格", "Ctrl+Delete", |desk, cx| {
                desk.remove_shot(cx)
            }),
        ];
        let items = items.map(|(says, keys, act)| self.item(says, keys, false, cx, act));
        items.into_iter().map(|i| i.into_any_element()).collect()
    }

    /// One of the things that a bubble offers.
    pub(super) fn offer(
        &self,
        says: impl Into<SharedString>,
        on: bool,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Window, &mut Context<Desk>) + 'static,
    ) -> Stateful<Div> {
        let says = says.into();
        let id = gpui::ElementId::Name(says.clone());
        self.button(id, cx, move |desk, _, window, cx| act(desk, window, cx))
            .flex_none()
            .h(px(36.))
            .px(px(13.))
            .rounded(px(10.))
            .hover(|d| d.bg(theme::hover()))
            .when(on, |d| {
                let d = d.text_color(theme::accent());
                d.font_weight(FontWeight::SEMIBOLD)
            })
            .child(says)
    }

    fn last_card(&self, cx: &mut Context<Self>) -> [Stateful<Div>; 2] {
        let copy = if self.board.shot(self.slot.shot).last.blank() {
            "把首帧复制过来改"
        } else {
            "用首帧盖过来"
        };
        [
            self.offer(copy, false, cx, |desk, _, cx| {
                desk.card = None;
                desk.last_from_first(cx);
            }),
            self.offer("不要尾帧", false, cx, |desk, _, cx| {
                desk.card = None;
                desk.no_last(cx);
            }),
        ]
    }

    fn mark_card(&self, slot: Slot, mark: &Mark, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if let Mark::Light(light) = mark {
            return self.light_card(*light, cx);
        }
        let mut all = Vec::new();
        for name in marks::ways(mark)
            .filter(|_| !slot.last)
            .into_iter()
            .flatten()
        {
            let on = self.board.shot(slot.shot).way == name;
            all.push(self.offer(name, on, cx, move |desk, _, cx| {
                desk.edit_shot(cx, |shot| shot.way = name);
            }));
        }
        if let Mark::Words(note) = mark {
            let at = note.at;
            all.push(self.offer("改字", false, cx, move |desk, window, cx| {
                let old = desk.picked.map(|p| p.1);
                desk.write_note(slot, at, old, window, cx);
            }));
        }
        all.push(self.offer("删掉", false, cx, |desk, _, cx| desk.remove_picked(cx)));
        all.into_iter().map(|o| o.into_any_element()).collect()
    }

    // The pen, and what is seen.

    fn pen_card(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut all = Vec::new();
        if self.tool.marks() {
            let kinds = [
                (Tool::Hand, "选和移动", "V"),
                (Tool::Camera, "镜头怎么动", "A"),
                (Tool::Frame, "推到哪里", "R"),
                (Tool::Subject, "人怎么走", "S"),
                (Tool::Light, "光从哪来", "G"),
                (Tool::Words, "写字", "T"),
            ];
            let kinds = kinds.map(|(tool, name, key)| {
                let on = self.tool == tool;
                let color = if on { theme::accent() } else { theme::text() };
                self.button(name, cx, move |desk, _, _, cx| {
                    desk.take(tool, cx);
                    desk.card = (tool == Tool::Words).then_some(Card::Pen);
                })
                .flex_col()
                .w(px(78.))
                .h(px(66.))
                .gap(px(6.))
                .rounded(px(12.))
                .text_size(px(12.))
                .text_color(color)
                .hover(|d| d.bg(theme::hover()))
                .tooltip(tip(format!("{name}（{key}）")))
                .child(icon(tool.sign(), color).size(px(24.)))
                .child(name)
            });
            all.push(div().flex().gap(px(2.)).children(kinds).into_any_element());
        }
        if let Some(which) = self.has_width() {
            let widths = (0..PENS.len()).map(|n| {
                let on = self.widths[which] == n;
                let dot = 3. + n as f32 * 3.;
                self.button(("width", n), cx, move |desk, _, _, _| {
                    desk.widths[which] = n
                })
                .w(px(38.))
                .h(px(44.))
                .rounded(px(10.))
                .when(on, |d| d.bg(theme::well()))
                .hover(|d| d.bg(theme::hover()))
                .tooltip(tip("[ 和 ] 调小调大"))
                .child(div().size(px(dot)).rounded_full().bg(if on {
                    theme::accent()
                } else {
                    theme::text()
                }))
            });
            all.push(div().flex().gap(px(2.)).children(widths).into_any_element());
            // The draft is always blue, and an eraser has no colour.
            if matches!(which, 1 | 3) {
                all.push(self.colours(cx).into_any_element());
            }
        }
        if self.tool == Tool::Pen {
            let steady = REACH.iter().enumerate().map(|(n, (name, _))| {
                let on = self.store.steady == n;
                self.choice(name, "steady", on, cx, move |desk, _| {
                    desk.store.steady = n;
                    desk.store.keep();
                })
            });
            let steady = well().children(steady);
            all.push(option("防抖", steady).into_any_element());
        }
        if self.tool == Tool::Pen && self.layer == Layer::Draft {
            let seen = [("显示", true), ("藏起来", false)].map(|(name, on)| {
                self.choice(name, "draft", self.show.draft == on, cx, move |desk, _| {
                    desk.show_part(|show| &mut show.draft, on);
                })
            });
            let seen = well().children(seen);
            all.push(option("草稿", seen).into_any_element());
        }
        if self.tool == Tool::Eraser {
            let rubs = [
                ("刚才那支笔的", None),
                ("线稿", Some(Layer::Ink)),
                ("草稿", Some(Layer::Draft)),
            ];
            let rubs = rubs.map(|(name, layer)| {
                self.choice(name, "rubs", self.rubs == layer, cx, move |desk, _| {
                    desk.rubs = layer;
                })
            });
            let rubs = well().children(rubs);
            all.push(option("擦掉", rubs).into_any_element());
        }
        all
    }

    fn colours(&self, cx: &mut Context<Self>) -> Div {
        let all = INKS.into_iter().enumerate().map(|(n, color)| {
            let edge = if self.color == n {
                theme::accent()
            } else {
                gpui::transparent_black()
            };
            self.button(("colour", n), cx, move |desk, _, _, _| desk.color = n)
                .size(px(38.))
                .rounded_full()
                .border_2()
                .border_color(edge)
                .child(
                    div()
                        .size(px(22.))
                        .rounded_full()
                        .border_1()
                        .border_color(theme::line())
                        .bg(gpui::rgb(color)),
                )
        });
        div().flex().gap(px(4.)).mt(px(6.)).children(all)
    }

    fn eye(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut all = Vec::new();
        if !self.wall {
            all.push(heading("画面旁边").into_any_element());
            let sides = [("上一格和下一格", Beside::Near), ("镜头表", Beside::List)];
            for (name, beside) in sides {
                let on = self.store.beside == beside;
                let to = if on { Beside::Nothing } else { beside };
                let switch = self.switch(name, on, cx, move |desk, cx| desk.set_beside(to, cx));
                all.push(switch.into_any_element());
            }
            all.push(line().into_any_element());
            all.push(heading("画面上").into_any_element());
        }
        type Which = fn(&mut Show) -> &mut bool;
        let shows: [(&str, bool, Which); 3] = [
            ("草稿", self.show.draft, |s| &mut s.draft),
            ("线稿", self.show.ink, |s| &mut s.ink),
            ("箭头、画框和字", self.show.marks, |s| &mut s.marks),
        ];
        for (name, on, which) in shows {
            let switch = self.switch(name, on, cx, move |desk, _| desk.show_part(which, !on));
            all.push(switch.into_any_element());
        }
        all.push(line().into_any_element());
        all.push(heading("构图参考，不会交付").into_any_element());
        type Guide = fn(&mut Store) -> &mut bool;
        let guides: [(&str, bool, Guide); 2] = [
            ("三分线", self.store.thirds, |s| &mut s.thirds),
            ("安全框", self.store.safe, |s| &mut s.safe),
        ];
        let guides = guides.map(|(name, on, which)| {
            let (back, color) = if on {
                (theme::text(), theme::bar())
            } else {
                (theme::well(), theme::text())
            };
            self.button(name, cx, move |desk, _, _, _| {
                *which(&mut desk.store) = !on;
                desk.store.keep();
            })
            .flex_1()
            .h(px(36.))
            .rounded(px(10.))
            .bg(back)
            .text_color(color)
            .child(name)
        });
        let guides = div().flex().gap(px(8.)).px(px(8.)).children(guides);
        all.push(guides.into_any_element());
        all.push(line().into_any_element());
        let picture = self.board.picture(self.slot);
        if picture.reference.is_none() {
            let says = "参考图：拖进画面，或者按 Ctrl+V 粘贴。它不会交给 AI。";
            let says = heading(says).w(px(236.)).line_height(px(18.));
            all.push(says.into_any_element());
            return all;
        }
        let steps = [("25%", 25), ("50%", 50), ("75%", 75), ("100%", 100)];
        let steps = steps.map(|(name, opacity)| {
            let on = picture.opacity == opacity && self.show.reference;
            self.choice(name, "opacity", on, cx, move |desk, cx| {
                desk.show.reference = true;
                desk.edit(desk.slot, cx, |p| p.opacity = opacity);
            })
            .px(px(8.))
        });
        let steps = well().children(steps);
        all.push(heading("参考图").into_any_element());
        all.push(div().px(px(8.)).flex().child(steps).into_any_element());
        let away = self.item("拿掉参考图", "", false, cx, |desk, cx| {
            desk.edit(desk.slot, cx, |p| p.reference = None);
        });
        all.push(away.mt(px(4.)).px(px(8.)).into_any_element());
        all
    }

    /// The usual things around the pen, for a hand that stays where it is.
    fn ring(&self, at: Point<Pixels>, cx: &mut Context<Self>) -> AnyElement {
        let room = self.bounds.size;
        let within = |v: Pixels, room: Pixels| v.min(room - px(146.)).max(px(146.));
        let middle = point(within(at.x, room.width), within(at.y, room.height));
        let items: [(&str, Act); 8] = [
            ("线稿", |desk, cx| desk.draw_on(Layer::Ink, cx)),
            ("橡皮", |desk, cx| desk.take(Tool::Eraser, cx)),
            ("下一格", |desk, cx| desk.go_by(1, cx)),
            ("画框", |desk, cx| desk.take(Tool::Frame, cx)),
            ("运镜", |desk, cx| desk.take(Tool::Camera, cx)),
            ("重做", |desk, cx| desk.step(false, cx)),
            ("撤销", |desk, cx| desk.step(true, cx)),
            ("草稿", |desk, cx| desk.draw_on(Layer::Draft, cx)),
        ];
        let items = items.into_iter().zip(around()).enumerate();
        let items = items.map(|(n, ((name, act), (x, y)))| {
            self.button(("ring", n), cx, move |desk, _, _, cx| {
                desk.card = None;
                act(desk, cx);
            })
            .absolute()
            .left(px(116. + x))
            .top(px(116. + y))
            .size(px(ROUND))
            .rounded_full()
            .bg(theme::bar())
            .shadow_lg()
            .hover(|d| d.bg(theme::text()).text_color(theme::bar()))
            .occlude()
            .child(over(&self.solid))
            .child(name)
        });
        let spots = self.spots.clone();
        div()
            .absolute()
            .left(middle.x - px(146.))
            .top(middle.y - px(146.))
            .size(px(292.))
            .child(told(move |at| {
                spots.borrow_mut().insert(CARD, at);
            }))
            .children(items)
            .into_any_element()
    }

    /// What is written on the button that says how long a shot is.
    pub(super) fn long(&self, shot: usize) -> (String, bool) {
        let time = self.board.shot(shot).time;
        match time {
            0 => (
                format!("默认 {} 秒", seconds(film::long(self.board.shot(shot)))),
                false,
            ),
            time => (format!("{} 秒", seconds(time)), true),
        }
    }
}

pub(super) fn card_body() -> Div {
    let shadow = BoxShadow::new(px(0.), px(8.), gpui::black().opacity(0.2));
    div()
        .relative()
        .rounded(px(16.))
        .border_1()
        .border_color(theme::line())
        .bg(theme::bar())
        .shadow(vec![shadow.blur_radius(px(28.))])
        .occlude()
}

//! The card at the pointer: a picture's or a film's new size, or how many bytes it may have. The number is chosen already, so that the next
//! key writes another; Enter does it, and Escape takes the card away.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use convert_core::{Dots, Spoken, To};
use gpui::prelude::*;
use gpui::{
    canvas, div, img, px, relative, AnyElement, Bounds, Context, Div, Entity, Focusable,
    FontWeight, MouseButton, Pixels, Role, SharedString, Size, Subscription, Toggled, Window,
};
use lang::{tr, trf, Text};
use line_field::{Field, Said};

use super::parts::{button, letters, ring, shadow, tap};
use super::worth::{self, About, Typed, Will};
use super::{draw, field, is_film, shown, theme, Ask, Shown};
use crate::work::name;

const WIDE: f32 = 300.;
/// Around it, for its shadow.
pub const ROOM: f32 = 36.;
const INSIDE: f32 = 16.;
const HEAD: f32 = 40.;
const ROW: f32 = 36.;
/// The dots of the picture that are read for the small one at its head.
pub const SEEN: u32 = 320;

/// Of the window: what is on it is always as high.
pub fn size(ask: Ask) -> Size<Pixels> {
    let two = if ask == Ask::Size { 31. + 14. } else { 0. };
    let high = INSIDE * 2. + HEAD + 14. + two + ROW + 12. + 20. + 14. + 34.;
    gpui::size(px(WIDE + ROOM * 2.), px(high + ROOM * 2.))
}

/// What is to be done, or nothing.
pub type Done = Rc<dyn Fn(Option<To>)>;

pub struct Card {
    ask: Ask,
    about: About,
    /// Of the one, if it is one.
    name: Option<SharedString>,
    small: Shown,
    percent: Entity<Field>,
    wide: Entity<Field>,
    high: Entity<Field>,
    most: Entity<Field>,
    /// The sides and not the hundredths.
    by_sides: bool,
    /// The side the person wrote last, if any, and whether that is the width: it is not to be another when the picture was read.
    written: Option<bool>,
    /// What was typed is to be done as soon as the picture is read.
    waits: bool,
    /// Where the line for the hundredths is, and whether the pointer has it.
    track: Rc<Cell<Bounds<Pixels>>>,
    pulls: bool,
    done: Done,
    _hears: [Subscription; 4],
}

/// What the fields are called for somebody who does not see them: of a hundred, width, height and bytes.
const NAMES: [Text; 4] = [
    Text::new("百分比", "Percent"),
    Text::new("宽", "Width"),
    Text::new("高", "Height"),
    Text::new("最多多少 MB", "Largest size in MB"),
];

impl Card {
    pub fn new(
        ask: Ask,
        files: &[PathBuf],
        done: Done,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Card {
        let bytes = |f: &PathBuf| std::fs::metadata(f).map_or(0, |m| m.len());
        let about = About {
            count: files.len(),
            is_film: files.iter().any(|f| is_film(f)),
            size: None,
            unread: None,
            is_unknown: false,
            largest: files.iter().map(bytes).max().unwrap_or(0),
        };
        let name = match files {
            [one] => Some(name(one).into()),
            _ => None,
        };
        let mut number = |text, name| field(text, name, 16., cx);
        let most = if about.is_film { "20" } else { "2" };
        let [percent, wide, high, most] =
            [0, 1, 2, 3].map(|n| number(["60", "1920", "1080", most][n], NAMES[n].s()));
        let hears = [&percent, &wide, &high, &most];
        let hears = hears.map(|f| cx.subscribe_in(f, window, Self::heard));
        let card = Card {
            ask,
            about,
            name,
            small: None,
            percent,
            wide,
            high,
            most,
            by_sides: false,
            written: None,
            waits: false,
            track: Rc::default(),
            pulls: false,
            done,
            _hears: hears,
        };
        card.begin(window, cx);
        let done = card.done.clone();
        window.on_window_should_close(cx, move |_, _| {
            done(None);
            true
        });
        card
    }

    /// It is in another language now. What is typed and chosen stays.
    pub fn reword(&mut self, cx: &mut Context<Self>) {
        let fields = [&self.percent, &self.wide, &self.high, &self.most];
        for (field, name) in fields.into_iter().zip(NAMES) {
            field.update(cx, |f, cx| f.rename("", name.s(), cx));
        }
        cx.notify();
    }

    /// The number has the keyboard, and the next key writes another.
    fn begin(&self, window: &mut Window, cx: &mut Context<Self>) {
        let first = match (self.ask, self.by_sides) {
            (Ask::Bytes, _) => &self.most,
            (_, true) => &self.wide,
            _ => &self.percent,
        };
        self.choose(first, window, cx);
    }

    fn choose(&self, field: &Entity<Field>, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&field.focus_handle(cx), cx);
        field.update(cx, |f, cx| f.select_all(cx));
    }

    /// The first picture was read. Only of one the size is said: others have others.
    pub fn seen(&mut self, size: (u32, u32), dots: &Dots, cx: &mut Context<Self>) {
        self.small = shown(draw::square(dots, 120));
        if self.about.count == 1 {
            self.about.size = Some(size);
            if let Some(by_width) = self.written {
                self.follow(by_width, cx);
            } else {
                let wide = size.0.min(1920);
                let high = worth::beside(wide, size.1, size.0);
                for (field, side) in [(&self.wide, wide), (&self.high, high)] {
                    field.update(cx, |f, cx| f.set(&side.to_string(), cx));
                }
            }
        }
        self.goes_on(cx);
    }

    /// It cannot be read, for this reason.
    pub fn unseen(&mut self, why: Spoken, cx: &mut Context<Self>) {
        if self.about.count == 1 {
            self.about.unread = Some(why);
        }
        self.goes_on(cx);
    }

    /// Nothing here can read it yet: it is not waited for.
    pub fn unknown(&mut self, cx: &mut Context<Self>) {
        self.about.is_unknown = true;
        self.goes_on(cx);
    }

    fn goes_on(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.waits) {
            self.go(cx);
        }
        cx.notify();
    }

    fn heard(
        &mut self,
        field: &Entity<Field>,
        said: &Said,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_side = *field == self.wide || *field == self.high;
        if *said != Said::Enter {
            self.waits = false;
        }
        match said {
            Said::Changed if is_side => {
                self.written = Some(*field == self.wide);
                self.follow(*field == self.wide, cx);
            }
            Said::Enter => self.go(cx),
            Said::Escape => (self.done)(None),
            Said::Tab if is_side => {
                let other = match *field == self.wide {
                    true => &self.high,
                    false => &self.wide,
                };
                self.choose(other, window, cx);
            }
            Said::Up | Said::Down => {
                let step = if *said == Said::Up { 1 } else { -1 };
                let now = worth::whole(field.read(cx).text()).unwrap_or(1);
                let next = now.saturating_add_signed(step).max(1);
                field.update(cx, |f, cx| f.set(&next.to_string(), cx));
                if is_side {
                    self.written = Some(*field == self.wide);
                    self.follow(*field == self.wide, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// The other side goes with the one that was written, where there is one picture.
    fn follow(&mut self, by_width: bool, cx: &mut Context<Self>) {
        let Some((wide, high)) = self.about.size else {
            return;
        };
        let (from, to, of) = match by_width {
            true => (&self.wide, &self.high, (high, wide)),
            false => (&self.high, &self.wide, (wide, high)),
        };
        if let Some(side) = worth::whole(from.read(cx).text()) {
            let other = worth::beside(side, of.0, of.1).to_string();
            to.update(cx, |f, cx| f.set(&other, cx));
        }
    }

    fn will(&self, cx: &Context<Self>) -> Result<Will, String> {
        let text = |field: &Entity<Field>| field.read(cx).text().to_owned();
        let typed = match (self.ask, self.by_sides) {
            (Ask::Bytes, _) => &Typed::Most(&text(&self.most)),
            (_, true) => &Typed::Sides(&text(&self.wide), &text(&self.high)),
            _ => &Typed::Percent(&text(&self.percent)),
        };
        worth::will(typed, &self.about)
    }

    fn go(&mut self, cx: &Context<Self>) {
        match self.will(cx) {
            Ok(will) => (self.done)(Some(will.to)),
            Err(_) => self.waits = self.by_sides && self.about.is_read_first(),
        }
    }

    pub fn turn(&mut self, by_sides: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.by_sides = by_sides;
        self.waits = false;
        self.begin(window, cx);
        cx.notify();
    }

    /// The pointer has the line for the hundredths.
    fn pull(&mut self, at: Pixels, cx: &mut Context<Self>) {
        let track = self.track.get();
        // The knob does not leave it.
        let room = track.size.width - px(KNOB);
        let part = (at - track.left() - px(KNOB / 2.)) / room.max(px(1.));
        let percent = (part.clamp(0., 1.) * 99.).round() as u32 + 1;
        let percent = percent.to_string();
        self.percent.update(cx, |f, cx| f.set(&percent, cx));
        cx.notify();
    }

    fn head(&self) -> Div {
        let title = match self.ask {
            Ask::Bytes => tr!("压缩", "Compress"),
            _ => tr!("调整尺寸", "Resize"),
        };
        let more = match (self.ask, self.about.size) {
            (Ask::Bytes, _) if self.about.count > 1 => {
                trf!(
                    "，最大的 {}",
                    ", largest {}",
                    worth::bytes(self.about.largest)
                )
            }
            (Ask::Bytes, _) => trf!("，{}", ", {}", worth::bytes(self.about.largest)),
            (_, Some(size)) => trf!("，{}", ", {}", worth::sides(size)),
            _ => String::new(),
        };
        let small = div()
            .flex_none()
            .size(px(HEAD))
            .rounded(px(8.))
            .bg(theme::fill())
            .when_some(self.small.clone(), |d, small| {
                d.child(img(small).size_full().rounded(px(8.)))
            });
        let count = self.about.count;
        let name = self.name.clone().unwrap_or_else(|| {
            let all = match self.about.is_film {
                true => {
                    trf!(zh: ("{count} 个视频"), en: ("{}", lang::count(count, "video", "videos")))
                }
                false => {
                    trf!(zh: ("{count} 张图片"), en: ("{}", lang::count(count, "image", "images")))
                }
            };
            all.into()
        });
        let name = div().min_w_0().truncate().child(name);
        let under = div()
            .flex()
            .text_size(px(12.))
            .line_height(px(17.))
            .text_color(theme::ink2())
            .child(name)
            .child(div().flex_none().child(more));
        let title = div()
            .text_size(px(14.))
            .line_height(px(20.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(title);
        div()
            .flex()
            .items_center()
            .gap(px(11.))
            .h(px(HEAD))
            .child(small)
            .child(div().flex_1().min_w_0().child(title).child(under))
    }

    fn two(&self, cx: &mut Context<Self>) -> Div {
        let one = |id, label, by_sides, cx: &mut Context<Self>| {
            let is = self.by_sides == by_sides;
            let card = cx.entity();
            tap(id, label, move |window, cx| {
                card.update(cx, |card, cx| card.turn(by_sides, window, cx));
            })
            .role(Role::RadioButton)
            .aria_toggled(Toggled::from(is))
            .flex_1()
            .h_full()
            .rounded(px(7.))
            .when(is, |d| {
                d.bg(theme::thumb())
                    .font_weight(FontWeight::SEMIBOLD)
                    .shadow(vec![shadow(1., 4., 0.16)])
            })
            .child(label)
        };
        div()
            .mt(px(14.))
            .flex()
            .h(px(31.))
            .p(px(2.))
            .rounded(px(9.))
            .bg(theme::fill())
            .child(one("by-percent", tr!("百分比", "Percent"), false, cx))
            .child(one("by-sides", tr!("像素", "Pixels"), true, cx))
    }

    /// A box with a number and what it counts.
    fn number(
        &self,
        field: &Entity<Field>,
        unit: &'static str,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let has = field.focus_handle(cx).is_focused(window);
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .min_w_0()
            .h(px(ROW))
            .px(px(11.))
            .rounded(px(9.))
            .bg(theme::fill())
            .when(has, |d| {
                d.shadow(vec![ring(theme::blue(), 2.)]).bg(theme::window())
            })
            .font_weight(FontWeight::SEMIBOLD)
            .child(div().flex_1().min_w_0().h(px(24.)).child(field.clone()))
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(theme::ink2())
                    .child(unit),
            )
    }

    fn slider(&self, cx: &mut Context<Self>) -> AnyElement {
        let percent = worth::whole(self.percent.read(cx).text()).unwrap_or(1);
        let part = (percent.clamp(1, 100) - 1) as f32 / 99.;
        let track = self.track.clone();
        let bar = |color| div().absolute().h(px(5.)).rounded(px(2.5)).bg(color);
        // The knob's middle is where the part ends, and its edges stay on the line.
        let knob = div()
            .absolute()
            .left(relative(part))
            .ml(px(-KNOB * part))
            .size(px(KNOB))
            .rounded_full()
            .bg(gpui::white())
            .shadow(vec![shadow(1., 5., 0.35)]);
        div()
            .id("percent")
            .debug_selector(|| "percent".into())
            .role(Role::Slider)
            .aria_label(tr!("百分比", "Percent"))
            .aria_value(format!("{percent}%"))
            .relative()
            .flex()
            .items_center()
            .flex_1()
            .h(px(KNOB + 4.))
            .cursor_pointer()
            .child(
                canvas(move |bounds, _, _| track.set(bounds), |_, (), _, _| ())
                    .absolute()
                    .size_full(),
            )
            .child(bar(theme::fill()).w_full())
            .child(bar(theme::blue()).w(relative(part.max(0.03))))
            .child(knob)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|card, e: &gpui::MouseDownEvent, _, cx| {
                    card.pulls = true;
                    card.pull(e.position.x, cx);
                }),
            )
            .into_any_element()
    }

    fn row(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let row = div().flex().items_center().gap(px(10.)).h(px(ROW));
        match (self.ask, self.by_sides) {
            (Ask::Bytes, _) => row
                .child(
                    div()
                        .flex_none()
                        .child(match (self.about.is_film, self.about.count) {
                            (true, 1) => tr!("每个不超过", "Up to"),
                            (false, 1) => tr!("每张不超过", "Up to"),
                            (true, _) => tr!("每个不超过", "Each up to"),
                            (false, _) => tr!("每张不超过", "Each up to"),
                        }),
                )
                .child(self.number(&self.most, "MB", window, cx).flex_1()),
            (_, true) => row
                .child(
                    self.number(&self.wide, tr!("宽", "Width"), window, cx)
                        .flex_1(),
                )
                .child(div().flex_none().text_color(theme::ink2()).child("×"))
                .child(
                    self.number(&self.high, tr!("高", "Height"), window, cx)
                        .flex_1(),
                ),
            _ => {
                let slider = self.slider(cx);
                let number = self.number(&self.percent, "%", window, cx);
                row.child(slider).child(number.flex_none().w(px(86.)))
            }
        }
    }
}

const KNOB: f32 = 20.;

impl Render for Card {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let will = self.will(cx);
        let is_ready = will.is_ok();
        let under = div()
            .mt(px(12.))
            .h(px(20.))
            .flex()
            .gap(px(5.))
            .line_height(px(20.))
            .text_color(theme::ink2());
        let under = match will {
            Ok(Will { says, size, .. }) => under.child(says).child(
                div()
                    .text_color(theme::ink())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(size),
            ),
            Err(why) => under.child(why),
        };
        let (no, yes) = (cx.entity(), cx.entity());
        let does = match self.ask {
            Ask::Bytes => tr!("压缩", "Compress"),
            _ => tr!("调整", "Resize"),
        };
        let foot = div()
            .mt(px(14.))
            .flex()
            .gap(px(8.))
            .child(button(
                "no",
                tr!("取消", "Cancel"),
                false,
                true,
                move |_, cx| {
                    no.update(cx, |card, _| (card.done)(None));
                },
            ))
            .child(button("yes", does, true, is_ready, move |_, cx| {
                yes.update(cx, |card, cx| card.go(cx));
            }));
        let card = div()
            .w(px(WIDE))
            .p(px(INSIDE))
            .rounded(px(14.))
            .bg(theme::window())
            .border_1()
            .border_color(theme::line())
            .shadow(vec![shadow(8., 24., 0.26), shadow(1., 4., 0.12)])
            .child(self.head())
            .when(self.ask == Ask::Size, |d| d.child(self.two(cx)))
            .child(self.row(window, cx).mt(px(14.)))
            .child(under)
            .child(foot);
        div()
            .id("card")
            .role(Role::Dialog)
            .size_full()
            .p(px(ROOM))
            .font(letters())
            .text_size(px(13.))
            .text_color(theme::ink())
            .on_mouse_move(cx.listener(|card, e: &gpui::MouseMoveEvent, _, cx| {
                if card.pulls && e.pressed_button == Some(MouseButton::Left) {
                    card.pull(e.position.x, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|card, _, window, cx| {
                    if std::mem::take(&mut card.pulls) {
                        card.begin(window, cx);
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|card, _, _, _| card.pulls = false),
            )
            .child(card)
    }
}

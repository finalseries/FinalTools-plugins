//! The window for a colour: the picture, a glass at the pointer with the dots around it, and what the colour is called. A press
//! copies it. The wheel makes the picture larger, and it can be pulled about then; the arrow keys go from dot to dot.

use std::rc::Rc;
use std::time::Duration;

use convert_core::{Dots, Spoken};
use gpui::prelude::*;
use gpui::{
    div, img, point, px, rgb as plain, AnyElement, ClipboardItem, Context, Div, FocusHandle, Hsla,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollEvent, SharedString, Task, Window, WindowControlArea,
};
use lang::{tr, trf};

use super::draw::{hex, hsl, rgb, Colour, Ground, Picture};
use super::parts::{letters, shadow, tap};
use super::{shown, theme, win, Shown};

pub const WIDE: f32 = 760.;
pub const HIGH: f32 = 600.;
const HEAD: f32 = 42.;
const FOOT: f32 = 64.;
const GLASS: f32 = 132.;
/// A dot of the picture is never more of the screen's than this.
const MOST: f64 = 48.;
/// How long it is said that something was copied.
const COPIED: Duration = Duration::from_millis(900);
/// The last ones that were taken.
const OLD: usize = 5;

/// A way a colour is written: its button, its name, and how.
type Way = (&'static str, &'static str, fn(Colour) -> String);

const WAYS: [Way; 3] = [
    ("hex", "HEX", hex),
    ("rgb", "RGB", rgb),
    ("hsl", "HSL", hsl),
];

enum State {
    Reading,
    There(Picture),
    /// It cannot be read, and why.
    Bad(Spoken),
}

/// The place for the picture, in dots of the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Place {
    wide: u32,
    high: u32,
    scale: f32,
}

/// What was drawn last, and of what.
#[derive(Default)]
struct Drawn<K> {
    of: Option<K>,
    image: Shown,
}

pub struct Pick {
    name: SharedString,
    state: State,
    place: Place,
    /// Dots of the screen for one of the picture, if it is not as large as it fits. And the place in the picture that is in the
    /// middle.
    zoom: Option<f64>,
    middle: (f64, f64),
    /// The one under the glass.
    dot: (u32, u32),
    taken: Option<Colour>,
    old: Vec<Colour>,
    /// Which of the ways was copied, if it was, and until when that is said.
    copied: Option<(usize, bool, Task<()>)>,
    /// Where the button went down, what was in the middle then, and whether the picture goes along.
    press: Option<(Point<Pixels>, (f64, f64), bool)>,
    hides: bool,
    part: Drawn<(Place, u64, (u64, u64), bool)>,
    glass: Drawn<((u32, u32), u32, bool)>,
    close: Rc<dyn Fn()>,
    focus: FocusHandle,
}

impl Pick {
    pub fn new(
        name: String,
        close: Rc<dyn Fn()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Pick {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let closes = close.clone();
        window.on_window_should_close(cx, move |_, _| {
            closes();
            true
        });
        Pick {
            name: name.into(),
            state: State::Reading,
            place: Place::default(),
            zoom: None,
            middle: (0., 0.),
            dot: (0, 0),
            taken: None,
            old: Vec::new(),
            copied: None,
            press: None,
            hides: false,
            part: Drawn::default(),
            glass: Drawn::default(),
            close,
            focus,
        }
    }

    pub fn seen(&mut self, seen: Result<Dots, Spoken>, cx: &mut Context<Self>) {
        self.state = match seen {
            Ok(dots) => {
                let (wide, high) = dots.size;
                self.dot = (wide / 2, high / 2);
                self.middle = (f64::from(wide) / 2., f64::from(high) / 2.);
                State::There(Picture::new(dots))
            }
            Err(why) => State::Bad(why),
        };
        cx.notify();
    }

    /// Windows has the title as it was handed over.
    pub fn reword(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.set_window_title(&super::title(&self.name));
        cx.notify();
    }

    fn picture(&self) -> Option<&Picture> {
        match &self.state {
            State::There(picture) => Some(picture),
            _ => None,
        }
    }

    /// As large as all of it can be seen. Dots that are larger than the screen's are all of the same size.
    fn fit(&self) -> f64 {
        let (wide, high) = self.picture().map_or((1, 1), Picture::size);
        let (across, down) = (f64::from(self.place.wide), f64::from(self.place.high));
        let fit = (across / f64::from(wide)).min(down / f64::from(high));
        let fit = if fit > 1. { fit.floor() } else { fit };
        fit.clamp(1e-4, MOST)
    }

    fn zoom(&self) -> f64 {
        let fit = self.fit();
        self.zoom.map_or(fit, |zoom| zoom.clamp(fit, MOST))
    }

    /// As much of the picture as there can be is in sight.
    fn settle(&mut self) {
        let Some(size) = self.picture().map(Picture::size) else {
            return;
        };
        let zoom = self.zoom();
        let side = |middle: f64, all: u32, room: u32| {
            let (all, half) = (f64::from(all), f64::from(room) / zoom / 2.);
            if all <= half * 2. {
                return all / 2.;
            }
            middle.clamp(half, all - half)
        };
        self.middle = (
            side(self.middle.0, size.0, self.place.wide),
            side(self.middle.1, size.1, self.place.high),
        );
    }

    /// Where in the picture a place in the window is.
    fn inside(&self, at: Point<Pixels>) -> (f64, f64) {
        let zoom = self.zoom();
        let side = |at: f32, room: u32, middle: f64| {
            (f64::from(at * self.place.scale) - f64::from(room) / 2.) / zoom + middle
        };
        (
            side(f32::from(at.x), self.place.wide, self.middle.0),
            side(f32::from(at.y) - HEAD, self.place.high, self.middle.1),
        )
    }

    /// Where in the window the middle of the dot under the glass is.
    fn at(&self) -> Point<Pixels> {
        let zoom = self.zoom();
        let side = |dot: u32, room: u32, middle: f64| {
            let at = (f64::from(dot) + 0.5 - middle) * zoom + f64::from(room) / 2.;
            at as f32 / self.place.scale.max(0.1)
        };
        point(
            px(side(self.dot.0, self.place.wide, self.middle.0)),
            px(side(self.dot.1, self.place.high, self.middle.1) + HEAD),
        )
    }

    /// Whether the picture is there, and not what is beside it. One that is hardly to be seen is easier to hit than it is large.
    fn is_on(&self, at: Point<Pixels>) -> bool {
        /// In dots of the screen.
        const LEAST: f64 = 8.;
        let Some(size) = self.picture().map(Picture::size) else {
            return false;
        };
        let (zoom, (x, y)) = (self.zoom(), self.inside(at));
        let side = |at: f64, all: u32| {
            let all = f64::from(all);
            let more = (LEAST / zoom - all).max(0.) / 2.;
            (-more..all + more).contains(&at)
        };
        side(x, size.0) && side(y, size.1)
    }

    fn colour(&self) -> Option<Colour> {
        let [r, g, b, a] = self.picture()?.dot(self.dot);
        (a > 0).then_some([r, g, b])
    }

    fn go(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((wide, high)) = self.picture().map(Picture::size) else {
            return;
        };
        // Beside the picture the pointer is one like any other, and the glass stays where it was.
        let is_on = self.is_on(at);
        self.hide(is_on);
        cx.notify();
        if !is_on {
            return;
        }
        let (x, y) = self.inside(at);
        let side = |at: f64, all: u32| (at.max(0.) as u32).min(all - 1);
        self.dot = (side(x, wide), side(y, high));
    }

    fn moved(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        /// A hand is never quite still.
        const STILL: f32 = 4.;
        let zoom = self.zoom() / f64::from(self.place.scale.max(0.1));
        let can_go = self.zoom() > self.fit();
        let is_down = e.pressed_button == Some(MouseButton::Left);
        if let Some((from, middle, goes)) = self.press.as_mut().filter(|_| is_down) {
            let by = (
                f32::from(e.position.x - from.x),
                f32::from(e.position.y - from.y),
            );
            *goes |= by.0.hypot(by.1) > STILL;
            if *goes && can_go {
                let to = (
                    middle.0 - f64::from(by.0) / zoom,
                    middle.1 - f64::from(by.1) / zoom,
                );
                self.middle = to;
                self.settle();
            }
        }
        self.go(e.position, cx);
    }

    fn rolled(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        // A notch is three lines.
        let notches = f32::from(e.delta.pixel_delta(px(20.)).y) / 60.;
        let (was, fixed) = (self.zoom(), self.inside(e.position));
        let zoom = was * 1.3f64.powf(notches.clamp(-4., 4.).into());
        let fit = self.fit();
        self.zoom = (zoom > fit).then_some(zoom.min(MOST));
        // What is under the pointer stays there.
        let part = was / self.zoom();
        self.middle = (
            fixed.0 + (self.middle.0 - fixed.0) * part,
            fixed.1 + (self.middle.1 - fixed.1) * part,
        );
        self.settle();
        self.go(e.position, cx);
    }

    fn key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some((wide, high)) = self.picture().map(Picture::size) else {
            if e.keystroke.key == "escape" {
                (self.close)();
            }
            return;
        };
        let held = &e.keystroke.modifiers;
        let step = if held.shift { 10 } else { 1 };
        let (x, y) = self.dot;
        let (x, y) = match e.keystroke.key.as_str() {
            "left" => (x.saturating_sub(step), y),
            "right" => ((x + step).min(wide - 1), y),
            "up" => (x, y.saturating_sub(step)),
            "down" => (x, (y + step).min(high - 1)),
            "escape" => return (self.close)(),
            "enter" | "space" if !e.is_held => return self.take(cx),
            "c" if held.control => return self.take(cx),
            _ => return,
        };
        self.dot = (x, y);
        // It is never out of sight.
        let zoom = self.zoom();
        let side = |dot: u32, middle: f64, room: u32| {
            let (dot, half) = (f64::from(dot) + 0.5, f64::from(room) / zoom / 2.);
            middle.clamp(dot - half + 0.5, (dot + half - 0.5).max(dot - half + 0.5))
        };
        self.middle = (
            side(x, self.middle.0, self.place.wide),
            side(y, self.middle.1, self.place.high),
        );
        self.settle();
        cx.notify();
    }

    /// The colour under the glass, which is copied as the web has it.
    fn take(&mut self, cx: &mut Context<Self>) {
        if let Some(colour) = self.colour() {
            self.has(colour, cx);
            self.copy(0, cx);
        }
    }

    fn has(&mut self, colour: Colour, cx: &mut Context<Self>) {
        self.taken = Some(colour);
        self.old.retain(|old| *old != colour);
        self.old.insert(0, colour);
        self.old.truncate(OLD);
        cx.notify();
    }

    fn copy(&mut self, way: usize, cx: &mut Context<Self>) {
        let Some(colour) = self.taken.or_else(|| self.colour()) else {
            return;
        };
        let text = WAYS[way].2(colour);
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        // It does not say when another program holds the clipboard.
        let there = cx.read_from_clipboard().and_then(|held| held.text());
        let over = cx.spawn(async move |pick, cx| {
            cx.background_executor().timer(COPIED).await;
            let _ = pick.update(cx, |pick, cx| {
                pick.copied = None;
                cx.notify();
            });
        });
        self.copied = Some((way, there == Some(text), over));
        cx.notify();
    }

    fn hide(&mut self, hides: bool) {
        if self.hides != hides {
            self.hides = hides;
            win::show_pointer(!hides);
        }
    }

    fn draw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let size = window.viewport_size();
        let scale = window.scale_factor();
        let dots = |side: f32| (side.max(1.) * scale).round() as u32;
        let place = Place {
            wide: dots(f32::from(size.width)),
            high: dots(f32::from(size.height) - HEAD - FOOT),
            scale,
        };
        if place != self.place {
            self.place = place;
            self.settle();
        }
        let (zoom, middle, dot, dark) = (self.zoom(), self.middle, self.dot, theme::dark());
        let State::There(picture) = &self.state else {
            return;
        };
        let ground: Ground = if dark { [70, 54] } else { [255, 222] };
        let of = (
            place,
            zoom.to_bits(),
            (middle.0.to_bits(), middle.1.to_bits()),
            dark,
        );
        if self.part.of != Some(of) {
            let made = picture.part((place.wide, place.high), zoom, middle, ground);
            let old = std::mem::replace(&mut self.part.image, shown(made));
            self.part.of = Some(of);
            if let Some(old) = old {
                cx.drop_image(old, Some(window));
            }
        }
        let side = (GLASS * scale).round() as u32;
        let of = (dot, side, dark);
        if self.glass.of != Some(of) {
            let old = std::mem::replace(
                &mut self.glass.image,
                shown(picture.glass(dot, side, ground)),
            );
            self.glass.of = Some(of);
            if let Some(old) = old {
                cx.drop_image(old, Some(window));
            }
        }
    }

    fn head(&self) -> Div {
        let size = self.picture().map(|p| super::worth::sides(p.size()));
        let close = self.close.clone();
        let cross = tap("close", tr!("关闭", "Close"), move |_, _| close())
            .w(px(46.))
            .h_full()
            .text_color(theme::ink2())
            .text_size(px(14.))
            .hover(|d| d.bg(gpui::rgb(0xc42b1c)).text_color(gpui::white()))
            .child("✕");
        div()
            .flex_none()
            .h(px(HEAD))
            .flex()
            .items_center()
            .child(
                div()
                    .window_control_area(WindowControlArea::Drag)
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pl(px(14.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(self.name.clone()),
                    )
                    .children(size.map(|size| {
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(theme::ink2())
                            .child(size)
                    })),
            )
            .child(cross)
    }

    fn middle(&self, cx: &mut Context<Self>) -> AnyElement {
        let place = div().flex_1().min_h_0().bg(theme::ground());
        let says = match &self.state {
            State::There(_) => None,
            State::Reading => Some(tr!("正在打开…", "Opening…").into()),
            State::Bad(why) => Some(why.to_string()),
        };
        if let Some(says) = says {
            return place
                .flex()
                .items_center()
                .justify_center()
                .px(px(40.))
                .text_center()
                .text_color(theme::ink2())
                .child(says)
                .into_any_element();
        }
        place
            .id("picture")
            .debug_selector(|| "picture".into())
            .children(self.part.image.clone().map(|part| img(part).size_full()))
            .on_hover(cx.listener(|pick, over, _, _| {
                if !over {
                    pick.hide(false);
                }
            }))
            .on_mouse_move(cx.listener(|pick, e, _, cx| pick.moved(e, cx)))
            .on_scroll(cx.listener(|pick, e, _, cx| pick.rolled(e, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|pick, e: &MouseDownEvent, window, cx| {
                    window.focus(&pick.focus, cx);
                    pick.press = Some((e.position, pick.middle, false));
                    pick.go(e.position, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|pick, e: &MouseUpEvent, _, cx| {
                    // What was pulled about was not meant to be taken.
                    let stays = pick.press.take().is_some_and(|(_, _, goes)| !goes);
                    if stays && pick.is_on(e.position) {
                        pick.take(cx);
                    }
                }),
            )
            .into_any_element()
    }

    /// Over all of the window: its middle is where the dot is.
    fn glass(&self, window: &Window) -> Option<Div> {
        let (glass, at) = (self.glass.image.clone()?, self.at());
        let colour = self.colour();
        let (half, dot) = (GLASS / 2., GLASS / super::draw::IN_GLASS as f32);
        let edge = colour.map_or(theme::ink2(), tone);
        let inside = |by: f32, size: f32| {
            let side = div().absolute().left(px(by)).top(px(by));
            side.size(px(size))
        };
        // Around the dot, which is not covered.
        let from = half - dot / 2.;
        let dark = inside(from - 1., dot + 2.)
            .border_1()
            .border_color(gpui::black().opacity(0.55));
        let white = inside(from, dot)
            .border(px(1.5))
            .border_color(gpui::white());
        // A rim, the colour, and the glass, each in the one before.
        let (rim, tint) = (1.5, 4.);
        let all = GLASS + 2. * (rim + tint);
        let lens = inside(tint, GLASS)
            .child(img(glass).size_full().rounded(px(half)))
            .child(dark)
            .child(white);
        let tint = inside(rim, all - 2. * rim)
            .rounded_full()
            .bg(edge)
            .child(lens);
        let round = div()
            .absolute()
            .left(at.x - px(all / 2.))
            .top(at.y - px(all / 2.))
            .size(px(all))
            .rounded_full()
            .bg(gpui::white())
            .shadow(vec![shadow(6., 22., 0.5)])
            .child(tint);
        let size = window.viewport_size();
        const LABEL: (f32, f32) = (78., 24.);
        let under = at.y + px(half + 12.);
        let top = match under + px(LABEL.1) > size.height - px(FOOT) {
            true => at.y - px(half + 12. + LABEL.1),
            false => under,
        };
        let left = (at.x - px(LABEL.0 / 2.))
            .min(size.width - px(LABEL.0 + 6.))
            .max(px(6.));
        let label = div()
            .absolute()
            .left(left)
            .top(top)
            .w(px(LABEL.0))
            .h(px(LABEL.1))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(12.))
            .bg(plain(0x1c1c1e))
            .text_color(gpui::white())
            .text_size(px(12.5))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child(colour.map_or(tr!("透明", "Transparent").into(), hex));
        Some(div().absolute().inset_0().child(round).child(label))
    }

    fn foot(&self, cx: &mut Context<Self>) -> Div {
        let colour = self.taken.or_else(|| self.colour());
        let swatch = div()
            .flex_none()
            .size(px(40.))
            .rounded(px(10.))
            .border_1()
            .border_color(theme::line())
            .bg(colour.map_or(theme::fill(), tone));
        let ways = WAYS.iter().enumerate().map(|(n, (id, name, write))| {
            let says = self.copied.as_ref().filter(|c| c.0 == n).map(|c| c.1);
            let (word, tint) = match says {
                Some(true) => (tr!("已复制", "Copied"), theme::blue()),
                Some(false) => (tr!("没复制成", "Not copied"), theme::ink()),
                None => (*name, theme::ink2()),
            };
            let pick = cx.entity();
            tap(*id, trf!("复制 {name}", "Copy {name}"), move |_, cx| {
                pick.update(cx, |pick, cx| pick.copy(n, cx));
            })
            .h(px(36.))
            .px(px(12.))
            .gap(px(7.))
            .rounded(px(9.))
            .bg(theme::fill())
            .hover(|d| d.bg(theme::over()))
            .child(div().text_size(px(11.)).text_color(tint).child(word))
            .child(colour.map_or("—".into(), write))
        });
        let ways: Vec<_> = ways.collect();
        let old = self.old.iter().enumerate().map(|(n, colour)| {
            let (pick, colour) = (cx.entity(), *colour);
            tap(("old", n), hex(colour), move |_, cx| {
                pick.update(cx, |pick, cx| {
                    pick.taken = Some(colour);
                    pick.copy(0, cx);
                });
            })
            .size(px(22.))
            .rounded_full()
            .border_1()
            .border_color(theme::line())
            .bg(tone(colour))
        });
        let old: Vec<_> = old.collect();
        div()
            .flex_none()
            .h(px(FOOT))
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(swatch.mr(px(4.)))
            .children(ways)
            .child(div().flex_1())
            .child(div().flex_none().flex().gap(px(6.)).children(old))
    }
}

#[cfg(test)]
impl Pick {
    /// For a picture: larger, near its corner, and some colours taken.
    pub fn near(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let (wide, high) = self.picture().unwrap().size();
        for part in [2, 3, 4, 5, 6, 7] {
            self.dot = (wide / part, high / part);
            self.take(cx);
        }
        self.zoom = Some(self.fit() * 3.);
        self.dot = (wide * 7 / 8, high * 15 / 16);
        self.middle = (wide.into(), high.into());
        self.settle();
    }
}

fn tone([r, g, b]: Colour) -> Hsla {
    plain(u32::from_be_bytes([0, r, g, b])).into()
}

impl Render for Pick {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draw(window, cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::window())
            .font(letters())
            .text_size(px(13.))
            .text_color(theme::ink())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|pick, e, _, cx| pick.key(e, cx)))
            .child(self.head())
            .child(self.middle(cx))
            .child(self.foot(cx))
            .children(self.glass(window))
    }
}

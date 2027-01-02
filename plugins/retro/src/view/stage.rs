//! What is under everything: the wall, and the picture of the game that grows out of its cover.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    canvas, div, linear_color_stop, linear_gradient, point, px, quad, size, AnyElement, Bounds,
    BoxShadow, Context, Corners, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PinchEvent, Pixels, RenderImage, ScrollDelta, ScrollEvent, SharedString, Window,
};
use own_window::hosted::LARGE;

use super::shell::{filled, is_wide, Around, Shell, Spot};
use super::{faces, theme, Board, Hold, Page};
use crate::kept::{Case, Face};
use crate::picture::Picture;
use crate::play::From;
use crate::wall::{middle, Seen, HIGH, LOW, NEAR};

/// How round the panel is at the bottom.
const ROUND: f32 = 8.;

/// The same when nothing of FinalTools' is under it.
pub fn round(size: (f32, f32)) -> f32 {
    if size.1 >= LARGE.1 {
        ROUND
    } else {
        0.
    }
}

/// As far as the pointer may tremble in a click.
const STILL: f32 = 5.;
/// A pause between two turns of the wheel that are not the same.
const PAUSE: Duration = Duration::from_millis(260);

/// Something to be painted, all of it known before.
struct Cover {
    bounds: Bounds<Pixels>,
    round: f32,
    image: Option<Arc<RenderImage>>,
    /// How dark the shadow under it is, and how far it falls.
    shade: f32,
    falls: f32,
    /// How much of the ground is over it.
    veil: f32,
}

/// The panel is only round at its bottom.
fn corners(round: f32) -> Corners<Pixels> {
    Corners {
        bottom_left: px(round),
        bottom_right: px(round),
        ..Corners::default()
    }
}

fn at(x: f32, y: f32, wide: f32, high: f32) -> Bounds<Pixels> {
    Bounds::new(
        point(px(x - wide / 2.), px(y - high / 2.)),
        size(px(wide), px(high)),
    )
}

/// The ground of a game: dark, with a little of its own colour.
pub fn night(picture: &Picture) -> Hsla {
    let mut sum = [0.; 3];
    let mut all = 0.;
    // Some of them are enough. The colourful count for more.
    for point in picture.points.iter().step_by(97) {
        let [r, g, b, _] = point.to_le_bytes().map(f32::from);
        let weight = 0.04 + (r.max(g).max(b) - r.min(g).min(b)) / 255.;
        for (sum, v) in sum.iter_mut().zip([r, g, b]) {
            *sum += v * weight;
        }
        all += weight;
    }
    let [r, g, b] = sum.map(|v| v / all.max(1.));
    let light = (0.2126 * r + 0.7152 * g + 0.0722 * b).max(1.);
    let middle = (r + g + b) / 3.;
    let part = |v: f32| {
        let v = (middle + (v - middle) * 1.45) * 11. / light;
        v.clamp(4., 34.) / 255.
    };
    gpui::Rgba {
        r: part(r),
        g: part(g),
        b: part(b),
        a: 1.,
    }
    .into()
}

fn smooth(t: f32) -> f32 {
    1. - (1. - t).powi(4)
}

impl Board {
    /// Another picture of the same game each time it is on the wall.
    fn face_of(&self, seen: &Seen) -> Face {
        let others = self.others(seen.spot.game);
        let at = (seen.spot.at.row + seen.spot.round).rem_euclid(3) as usize;
        match at {
            0 => Face::Cover,
            n => others.get(n - 1).copied().unwrap_or(Face::Cover),
        }
    }

    fn cover(&mut self, seen: &Seen, face: Face, window: &mut Window) -> Cover {
        let scale = window.scale_factor();
        let mut of = self.face(seen.spot.game, face);
        let mut image = self.faces.get(&of, seen.high * scale, window);
        if image.is_none() && face != Face::Cover {
            of.1 = Face::Cover;
            image = self.faces.get(&of, seen.high * scale, window);
        }
        let (x, y) = middle(self.size);
        let away = ((seen.x - x) / 980.).hypot((seen.y - y) / 800.);
        let zoom = self.look.zoom;
        Cover {
            bounds: at(seen.x, seen.y, seen.wide, seen.high),
            round: ((9. + 5. * seen.near) * zoom.min(1.)).max(5.),
            image,
            shade: if seen.near > 0.05 { seen.near } else { 0. },
            falls: seen.near * zoom,
            veil: (away * 0.42).min(0.3),
        }
    }

    /// All of the wall, the one in the middle last. And where there is no picture yet, the names.
    fn covers(&mut self, window: &mut Window) -> (Vec<Cover>, Vec<AnyElement>, Option<Cover>) {
        let all = self.wall.seen(self.look, self.size);
        let (mut covers, mut names) = (Vec::with_capacity(all.len()), Vec::new());
        let mut left = None;
        for seen in &all {
            let face = self.face_of(seen);
            let cover = self.cover(seen, face, window);
            if cover.image.is_none() && seen.wide > 60. {
                let name = self.games[seen.spot.game].found.name.clone();
                names.push(blank(&cover, name, seen.high / LOW));
            }
            covers.push(cover);
            // The one in the middle shows where the game was left.
            let is_at = self.at.is_some_and(|s| s.at == seen.spot.at);
            if is_at && seen.near > 0.55 && self.was_left(seen.spot.game) && face != Face::Left {
                let mut over = self.cover(seen, Face::Left, window);
                (over.shade, over.falls) = (0., (seen.near - 0.55) / 0.4);
                left = Some(over);
            }
        }
        (covers, names, left)
    }

    /// None where there is no room for it.
    pub(super) fn around(&self, case: Case, panel: (f32, f32), ratio: f32) -> Option<Around> {
        match case {
            Case::Drawn => Shell::of(panel, ratio).map(Around::Drawn),
            Case::Photo => Some(Around::Photo(self.photos.of(panel, is_wide(ratio)))),
            Case::Bare => None,
        }
    }

    /// The picture of the game, on its way from its cover to as large as it is to be. And what is around it, the one before first.
    fn grown(&mut self, window: &mut Window) -> Option<(Cover, Hsla, [Option<Around>; 2])> {
        for old in self.screen.old.drain(..) {
            let _ = window.drop_image(old);
        }
        if self.grown == 0. {
            return None;
        }
        let picture = self.screen.picture.clone();
        let ratio = picture.as_ref().map(|p| p.ratio());
        let game = self.game().map(|g| self.games[g].ratio());
        let ratio = ratio.or(game).unwrap_or(1.5);
        let t = smooth(self.grown);
        let zoom = self.look.zoom;
        let between = |a: f32, b: f32| a + (b - a) * t;
        let around = [self.was, self.shown].map(|case| self.around(case, self.size, ratio));
        let full = Spot::full(self.size);
        let [was, to] = around
            .each_ref()
            .map(|a| a.as_ref().map_or(full, |a| a.spot(self.size)));
        let (x, y) = middle(self.size);
        let high = HIGH * zoom;
        let spot = Spot { x, y, high }.toward(was.toward(to, smooth(self.cased)), t);
        let ready = picture.as_ref().map(|picture| {
            // Of one size on the whole way: only the graphics card makes it larger.
            let times = faces::times(picture, self.size.1 * window.scale_factor());
            match &self.screen.ready {
                Some((has, image)) if *has == times => image.clone(),
                _ => {
                    let image = faces::ready(picture, times);
                    let before = self.screen.ready.replace((times, image.clone()));
                    if let Some((_, old)) = before {
                        let _ = window.drop_image(old);
                    }
                    image
                }
            }
        });
        let cover = Cover {
            bounds: spot.bounds(ratio),
            round: between(14. * zoom.min(1.), 0.),
            image: ready,
            shade: 1. - t,
            falls: zoom,
            veil: 0.,
        };
        let ground = picture.map_or(gpui::black(), |p| night(&p));
        Some((cover, ground, around))
    }

    pub(super) fn stage(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.faces.begin();
        let round = round(self.size);
        let grown = self.grown(window);
        let wall = self.grown < 1.
            && !matches!(
                self.page,
                Page::Results
                    | Page::Consoles
                    | Page::Sort
                    | Page::Needs
                    | Page::Link
                    | Page::Which
                    | Page::Friends
            );
        let (covers, names, left) = match wall {
            true => self.covers(window),
            false => Default::default(),
        };
        let dark = smooth(self.grown);
        let blank = theme::blank();
        let paint = move |covers: Vec<Cover>, whole: Bounds<Pixels>, window: &mut Window| {
            // Not over the round corners of the panel.
            let mut part = whole;
            part.size.height -= px(round);
            let mask = gpui::ContentMask { bounds: part };
            window.with_content_mask(Some(mask), |window| {
                for cover in covers {
                    window.paint_layer(|window| draw(cover, whole.origin, blank, window));
                }
            });
        };
        let under = canvas(
            |_, _, _| {},
            move |whole, (), window, _| {
                ground(whole, round, theme::ground(), window);
                paint(covers, whole, window);
            },
        );
        let over = left.map(|cover| {
            let strong = cover.falls.min(1.);
            let one = canvas(
                |_, _, _| {},
                move |whole, (), window, _| paint(vec![cover], whole, window),
            );
            layer().opacity(strong).child(one.size_full())
        });
        let (held, goes) =
            (self.session.as_ref()).map_or((0, false), |s| (s.held, self.page == Page::Play));
        let cased = smooth(self.cased);
        let game = grown.map(|(cover, night, [was, now])| {
            // Under a whole handheld it would only be seen through it while that comes.
            let whole = now.is_some() && self.cased == 1.;
            let night = night.opacity(if whole { 0. } else { dark });
            let goes_away = if now.is_some() { 1. } else { 1. - cased };
            let around = [(was.filter(|_| self.cased < 1.), goes_away), (now, cased)].map(
                |(around, strong)| {
                    let around = around?;
                    let around = around.paint(cover.bounds, held, goes, corners(round));
                    Some(around.opacity(dark * strong))
                },
            );
            let under = canvas(
                |_, _, _| {},
                move |whole, (), window, _| ground(whole, round, night, window),
            );
            let picture = canvas(
                |_, _, _| {},
                move |whole, (), window, _| draw(cover, whole.origin, blank, window),
            );
            layer()
                .child(under.size_full())
                .children(around.into_iter().flatten())
                .child(layer().child(picture.size_full()))
        });
        let bottom = wall.then(|| {
            let ground = theme::ground();
            let part = |from, to| {
                linear_gradient(
                    0.,
                    linear_color_stop(ground, from),
                    linear_color_stop(ground.opacity(0.), to),
                )
            };
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .h(px(176.))
                .rounded_b(px(round))
                .bg(part(0.52, 1.))
        });
        let is_wall = self.page == Page::Wall;
        layer()
            .id("stage")
            .child(under.size_full())
            .children(over)
            .when(wall, |d| d.children(names))
            .children(bottom)
            .children(game)
            .when(is_wall, |d| {
                d.cursor(match self.hold {
                    Some(Hold { moved, .. }) if moved > STILL => gpui::CursorStyle::ClosedHand,
                    _ => gpui::CursorStyle::OpenHand,
                })
                .on_mouse_down(MouseButton::Left, cx.listener(Self::down))
                .on_mouse_move(cx.listener(Self::moved))
                .on_mouse_up(MouseButton::Left, cx.listener(Self::up))
                .on_mouse_up_out(MouseButton::Left, cx.listener(Self::up))
                .on_scroll(cx.listener(Self::wheeled))
                .on_pinch(cx.listener(|board, e: &PinchEvent, _, cx| {
                    board.zoom_by(1. + e.delta, cx);
                }))
            })
            .into_any_element()
    }

    fn down(&mut self, e: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.menu {
            self.menu = false;
            return self.changed(cx);
        }
        let at = (f32::from(e.position.x), f32::from(e.position.y));
        self.hold = Some(Hold {
            from: at,
            last: at,
            at: Instant::now(),
            moved: 0.,
            speed: (0., 0.),
        });
    }

    fn moved(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(hold) = &mut self.hold else { return };
        if e.pressed_button != Some(MouseButton::Left) {
            // It was let go where nobody told.
            self.hold = None;
            self.rest();
            return cx.notify();
        }
        let at = (f32::from(e.position.x), f32::from(e.position.y));
        let (x, y) = (at.0 - hold.last.0, at.1 - hold.last.1);
        hold.moved = hold
            .moved
            .max((at.0 - hold.from.0).hypot(at.1 - hold.from.1));
        if hold.moved <= STILL {
            return;
        }
        let time = (hold.at.elapsed().as_secs_f32() * 1000.).max(4.);
        let part = |old: f32, new: f32| old * 0.6 + new / time * 0.4;
        hold.speed = (part(hold.speed.0, x), part(hold.speed.1, y));
        (hold.last, hold.at) = (at, Instant::now());
        self.pull(x, y);
        cx.notify();
    }

    fn up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(hold) = self.hold.take() else { return };
        if hold.moved > STILL {
            let stood = hold.at.elapsed() > Duration::from_millis(80);
            self.throw(if stood { (0., 0.) } else { hold.speed });
            return cx.notify();
        }
        let seen = self.wall.seen(self.look, self.size);
        let hit = seen.iter().rev().find(|s| s.has(hold.from.0, hold.from.1));
        let Some(hit) = hit else { return };
        if self.at.is_some_and(|a| a.at == hit.spot.at) {
            return self.play(From::Left, cx);
        }
        self.at = Some(hit.spot);
        self.rest();
        if self.goal.zoom < 0.8 {
            self.zoom(1., cx);
        }
        cx.notify();
    }

    fn wheeled(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.games.is_empty() || self.menu {
            return;
        }
        let now = Instant::now();
        let new = self.wheel.is_none_or(|(at, _)| now - at > PAUSE);
        // From where it is as near as it gets, one more turn goes in.
        let settled = self.goal.zoom >= NEAR - 0.01 && self.look.zoom == self.goal.zoom;
        let enters = match self.wheel {
            Some((_, enters)) if !new => enters,
            _ => settled,
        };
        self.wheel = Some((now, enters));
        let by = match e.delta {
            ScrollDelta::Lines(l) if l.x == 0. && !e.modifiers.shift => {
                // Three lines are one notch.
                (l.y.clamp(-9., 9.) * 0.057).exp()
            }
            ScrollDelta::Pixels(p) if e.modifiers.control => (f32::from(p.y) * 0.012).exp(),
            ScrollDelta::Lines(l) => {
                let x = if l.x == 0. { l.y } else { l.x };
                self.pull(x * 40., 0.);
                return self.rest_soon(cx);
            }
            ScrollDelta::Pixels(p) => {
                self.pull(p.x.into(), p.y.into());
                return self.rest_soon(cx);
            }
        };
        // Not one that is in another window: that would come as a surprise.
        let here = self.game().is_some_and(|g| !self.games[g].is_away());
        if enters && here && by > 1. {
            return self.play(From::Left, cx);
        }
        self.zoom_by(by, cx);
    }

    /// Nothing tells when the fingers left the touchpad.
    fn rest_soon(&mut self, cx: &mut Context<Self>) {
        self.rests = cx.spawn(async move |board, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(130))
                .await;
            let _ = board.update(cx, |board, cx| {
                board.rest();
                cx.notify();
            });
        });
        cx.notify();
    }
}

pub fn layer() -> gpui::Div {
    div().absolute().top_0().left_0().size_full()
}

fn blank(cover: &Cover, name: String, large: f32) -> AnyElement {
    let bounds = cover.bounds;
    div()
        .absolute()
        .left(bounds.origin.x)
        .top(bounds.origin.y)
        .w(bounds.size.width)
        .h(bounds.size.height)
        .p(px(10. * large))
        .flex()
        .items_center()
        .justify_center()
        .text_center()
        .text_size(px((14. * large).clamp(9., 22.)))
        .line_height(px((19. * large).clamp(12., 29.)))
        .text_color(theme::dim())
        .child(
            div()
                .max_h_full()
                .overflow_hidden()
                .child(SharedString::from(name)),
        )
        .into_any_element()
}

fn ground(whole: Bounds<Pixels>, round: f32, color: Hsla, window: &mut Window) {
    filled(whole, corners(round), color, window);
}

fn draw(cover: Cover, origin: gpui::Point<Pixels>, blank: Hsla, window: &mut Window) {
    let mut bounds = cover.bounds;
    bounds.origin += origin;
    let round = Corners::all(px(cover.round));
    if cover.shade > 0. {
        let shadow = BoxShadow::new(
            px(0.),
            px(26. * cover.falls),
            gpui::black().opacity(0.3 * cover.shade),
        );
        window.paint_drop_shadows(bounds, round, &[shadow.blur_radius(px(54. * cover.falls))]);
    }
    let none = gpui::transparent_black();
    let plain = |color: Hsla| quad(bounds, round, color, px(0.), none, Default::default());
    match cover.image {
        Some(image) => {
            let _ = window.paint_image(bounds, bounds, round, image, 0, false);
        }
        None => window.paint_quad(plain(blank)),
    }
    if cover.veil > 0.02 {
        window.paint_quad(plain(theme::ground().opacity(cover.veil)));
    }
    if cover.round > 0. {
        let line = quad(
            bounds,
            round,
            none,
            px(0.5),
            theme::line(),
            Default::default(),
        );
        window.paint_quad(line);
    }
}

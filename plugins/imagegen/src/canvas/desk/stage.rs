//! The boxes and the links, as they are seen from where the person looks.

use gpui::{
    canvas, div, percentage, point, px, svg, AnyElement, App, Bounds, CursorStyle, FontWeight,
    Hsla, MouseButton, MouseMoveEvent, MouseUpEvent, PathBuilder, Transformation,
};

use lang::{tr, trf};

use super::parts::{filled, icon, lifted, panel, resting, tip};
use super::shown::{Look, Shown};
use super::*;
use crate::canvas::graph::Node;
use crate::canvas::icons;
use crate::canvas::layout::{FAR, LETTER, LINE, PAD};

/// How round a picture is, and how far outside its ring lies.
pub(super) const ROUND: f32 = 16.;
const RING: f32 = 5.;
/// The pictures of a drawing side by side: their side, the gap, and how far above it they are.
const THUMB: f32 = 46.;
const BETWEEN: f32 = 12.;
const ABOVE: f32 = 68.;
/// The button that goes on from a picture.
const ADD: f32 = 32.;
/// How a dashed link goes: a dash, a gap, and how far in a second.
const DASH: (f32, f32) = (3., 9.);
const FLOWS: f32 = 17.;

pub(super) fn at((x, y): (f32, f32)) -> Point<Pixels> {
    point(px(x), px(y))
}

/// What is shown of a box' pictures.
#[derive(Default)]
struct Seen {
    own: Option<Shown>,
    /// Others that were made of it, which look out from behind.
    behind: Vec<Shown>,
    fog: Option<Shown>,
}

/// How a link looks.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Rests,
    Hot,
    /// Something is being made of it.
    Flows,
}

/// Links, which are painted at once.
pub(super) struct Lines {
    eye: View,
    links: Vec<([(f32, f32); 2], Way)>,
    since: f32,
}

/// 0:07.
pub(super) fn clock(since: Option<&Instant>) -> String {
    let s = since.map_or(0, |s| s.elapsed().as_secs());
    format!("{}:{:02}", s / 60, s % 60)
}

impl Desk {
    /// The mouse moves it.
    pub(super) fn held(&self, id: Id) -> bool {
        matches!(&self.hold, Some(Hold::Boxes { was, moved: true, .. })
            if was.iter().any(|w| w.0 == id))
    }

    /// Where a box is in the window. One that has just come is smaller.
    pub(super) fn place(&mut self, id: Id) -> Option<Area> {
        let a = layout::area(&self.board, self.board.graph.node(id)?);
        let (x, y) = self.eye.screen((a.x, a.y));
        let from = if self.born.contains(&id) { 0.72 } else { 1. };
        let born = self.moves.from(Key::Born(id), from, 1.);
        let held = self.held(id);
        let lift = self.moves.to(Key::Lift(id), f32::from(u8::from(held)));
        let k = self.eye.k;
        let scale = born * (1. + 0.025 * lift);
        let (w, h) = (a.w * k * scale, a.h * k * scale);
        Some(Area {
            x: x + (a.w * k - w) / 2.,
            y: y + (a.h * k - h) / 2.,
            w,
            h,
        })
    }

    fn sees(&self, node: &Node) -> bool {
        let (x, y) = self.eye.world((0., 0.));
        let (w, h) = (self.room.0 / self.eye.k, self.room.1 / self.eye.k);
        let own = layout::area(&self.board, node).grown(60.);
        own.meets(&Area { x, y, w, h })
    }

    pub(super) fn in_sight(&self) -> Vec<Id> {
        let nodes = self.board.graph.nodes.iter();
        nodes.filter(|n| self.sees(n)).map(|n| n.id).collect()
    }

    pub(super) fn busy(&self, id: Id) -> Option<Busy> {
        self.queue.busy(&self.path, id)
    }

    fn look_at(&mut self, id: Id, cx: &mut Context<Self>) -> Seen {
        let name = |d: &Self, id| d.board.picture(id).map(String::from);
        let own = name(self, id);
        let mut seen = Seen::default();
        if self.busy(id).is_some() {
            // The one that is changed, as long as there is none of its own.
            let first = self.board.graph.references(id).into_iter().next();
            let from = own.or_else(|| first.and_then(|f| name(self, f)));
            seen.fog = from.map(|n| self.own(&n, Look::Fog, cx));
            return seen;
        }
        if let Some(r) = self.board.results.get(&id) {
            let others = r.all.iter().enumerate().filter(|(n, _)| *n != r.at);
            let others: Vec<String> = others.map(|(_, m)| m.file.clone()).collect();
            let behind = others.iter().rev().take(2).rev();
            seen.behind = behind.map(|n| self.own(n, Look::Small, cx)).collect();
        }
        seen.own = own.map(|n| self.own(&n, Look::Small, cx));
        seen
    }

    pub(super) fn show_box(
        &mut self,
        id: Id,
        aimed: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let area = self.place(id)?;
        let seen = self.look_at(id, cx);
        let k = self.eye.k;
        let z = |v: f32| px(v * k);
        let picked = self.picked.contains(&id);
        let ring = f32::from(u8::from(picked || aimed));
        let ring = self.moves.to(Key::Ring(id), ring);
        let held = self.held(id);
        let held = self.moves.to(Key::Lift(id), f32::from(u8::from(held))) > 0.02 || held;
        let busy = self.busy(id);
        let node = self.board.graph.node(id)?.clone();
        let face = div()
            .absolute()
            .inset_0()
            .rounded(z(ROUND))
            .overflow_hidden()
            .bg(theme::card())
            .shadow(if held { lifted(k) } else { resting(k) });
        let face = match (&node.kind, busy) {
            (Kind::Words { text }, _) => {
                let empty = text.trim().is_empty();
                face.px(z(PAD.0))
                    .py(z(PAD.1))
                    .flex()
                    .items_center()
                    .text_size(z(LETTER))
                    .line_height(z(LINE))
                    .when(empty, |s| s.text_color(theme::pale()))
                    .child(
                        div()
                            .w_full()
                            .line_clamp(layout::MOST_LINES)
                            .child(if empty {
                                tr!("写一句共用的描述", "Write a shared description").to_string()
                            } else {
                                text.clone()
                            }),
                    )
            }
            (_, Some(busy)) => self.coming(id, busy, seen.fog, face, cx),
            (kind, None) => {
                let bad = matches!(seen.own, Some(Shown::Bad));
                let none = seen.own.is_none() || bad;
                let empty = none.then(|| {
                    let data = match kind {
                        Kind::Draw(_) => icons::DRAW,
                        _ => icons::PICTURE,
                    };
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(data, 30. * k, theme::pale()))
                });
                face.children(empty)
                    .children(seen.own.as_ref().and_then(|s| filled(s, ROUND * k)))
            }
        };
        let several = !seen.behind.is_empty();
        let shows = f32::from(u8::from(several && !picked));
        let shows = self.moves.to(Key::Behind(id), shows);
        let spread = if self.over == Some(id) { 13. } else { 9. };
        let count = seen.behind.len();
        let behind = seen.behind.iter().enumerate().map(|(n, shown)| {
            let far = (count - n) as f32;
            let scale = 1. - far * 0.055;
            let (w, h) = (area.w * scale, area.h * scale);
            div()
                .absolute()
                .left(px((area.w - w) / 2.))
                .top(px(-far * spread * k * shows))
                .w(px(w))
                .h(px(h))
                .rounded(z(ROUND))
                .bg(theme::card())
                .shadow(resting(k))
                .opacity(shows.clamp(0., 1.))
                .children(filled(shown, ROUND * k))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(z(ROUND))
                        .bg(theme::desk().opacity(0.2 * far)),
                )
        });
        let ring = (ring > 0.01).then(|| {
            div()
                .absolute()
                .inset(px(-RING * (0.4 + 0.6 * ring) - 2.))
                .rounded(px(ROUND * k + RING + 2.))
                .border_2()
                .border_color(theme::ring())
                .opacity(ring.clamp(0., 1.))
        });
        let below = (k >= FAR).then(|| self.caption(id, &node, area, picked));
        let one = div()
            .id(("box", id))
            .absolute()
            .left(px(area.x))
            .top(px(area.y))
            .w(px(area.w))
            .h(px(area.h))
            .block_mouse_except_scroll()
            .cursor(CursorStyle::Arrow)
            .on_hover(cx.listener(move |d, on: &bool, _, cx| {
                if *on {
                    d.over = Some(id);
                } else if d.over == Some(id) {
                    d.over = None;
                }
                cx.notify();
            }))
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
            .children(behind)
            .child(face)
            .children(ring)
            .children(below.flatten());
        Some(one.into_any_element())
    }

    /// What is written below a drawing: what it is of, or why it is not there.
    fn caption(&self, id: Id, node: &Node, area: Area, picked: bool) -> Option<AnyElement> {
        let Kind::Draw(draw) = &node.kind else {
            return None;
        };
        let k = self.eye.k;
        let z = |v: f32| px(v * k);
        let busy = self.busy(id).is_some();
        let failed = self.failed.get(&(self.path.clone(), id));
        let failed = failed.filter(|_| !busy);
        let old = !busy && self.made(id).is_some() && !self.board.right(id);
        let (text, color, lines) = match failed {
            Some(why) => (why.to_string(), theme::danger(), 4),
            None if picked => (draw.text.clone(), theme::text(), 2),
            None => (draw.text.clone(), theme::faint(), 2),
        };
        let old = (old && failed.is_none()).then(|| {
            div()
                .id(("old", id))
                .flex_none()
                .text_color(theme::accent())
                .tooltip(tip(tr!(
                    "它用到的东西改过了，这张还是旧的",
                    "Something this image uses has changed since it was created"
                )))
                .child(tr!("待重画", "Outdated"))
        });
        let row = div()
            .absolute()
            .left(z(2.))
            .top(px(area.h + 10. * k))
            .w(px(area.w - 4. * k))
            .flex()
            .gap(z(10.))
            .text_size(z(13.))
            .line_height(z(18.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(color)
                    .line_clamp(lines)
                    .child(text),
            )
            .children(old);
        Some(row.into_any_element())
    }

    /// How far what turns has turned.
    pub(super) fn turned(&self, cx: &App) -> f32 {
        let t = self.moves.now.duration_since(self.began).as_secs_f32();
        if cx.reduce_motion() {
            0.12
        } else {
            (t / 0.9).fract()
        }
    }

    /// A picture that is on its way: what it is made of, blurred and breathing.
    fn coming(
        &mut self,
        id: Id,
        busy: Busy,
        fog: Option<Shown>,
        face: gpui::Div,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let k = self.eye.k;
        let since = self.since.get(&(self.path.clone(), id));
        let more = busy.asked + busy.words + busy.queued;
        let several = if more > 1 {
            trf!(" {more} 张", " {more}")
        } else {
            String::new()
        };
        let said = match busy {
            Busy { asked, .. } if asked > 0 => trf!(
                "正在画{several} · {}",
                "Creating{several} · {}",
                clock(since)
            ),
            Busy { words, .. } if words > 0 => {
                trf!("正在改写 · {}", "Improving prompt · {}", clock(since))
            }
            Busy { waits: Some(n), .. } => trf!("{n} 秒后再试", "Trying again in {n} s"),
            _ => tr!("排队中", "Waiting").into(),
        };
        let t = self.moves.now.duration_since(self.began).as_secs_f32();
        let breath = match cx.reduce_motion() {
            true => 0.5,
            false => 0.5 - 0.5 * (t * 2.4).cos(),
        };
        let turned = self.turned(cx);
        let small = k < FAR;
        let sign = (!small).then(|| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(14. * k))
                .flex()
                .justify_center()
                .child(
                    div()
                        .h(px(27. * k))
                        .pl(px(8. * k))
                        .pr(px(12. * k))
                        .flex()
                        .items_center()
                        .gap(px(6. * k))
                        .rounded(px(13.5 * k))
                        .bg(gpui::white().opacity(0.92))
                        .text_color(gpui::rgb(0x1d1d1f))
                        .text_size(px(12. * k))
                        .font_weight(FontWeight::MEDIUM)
                        .whitespace_nowrap()
                        .child(
                            svg()
                                .data(icons::TURNING.as_bytes())
                                .size(px(15. * k))
                                .flex_none()
                                .text_color(theme::accent())
                                .with_transformation(Transformation::rotate(percentage(turned))),
                        )
                        .child(said),
                )
        });
        let picture = fog.as_ref().and_then(|f| filled(f, ROUND * k));
        let picture = picture.map(|p| {
            div()
                .absolute()
                .inset_0()
                .opacity(0.6 + 0.4 * breath)
                .child(p)
        });
        let plain = picture.is_none().then(|| {
            let color = theme::accent().opacity(0.08 + 0.1 * breath);
            div().absolute().inset_0().rounded(px(ROUND * k)).bg(color)
        });
        face.children(picture).children(plain).children(sign)
    }

    /// What stands around the box that is picked: its other pictures above it, and the button that goes on from it.
    pub(super) fn around(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut all = Vec::new();
        let Some(id) = self.one() else { return all };
        let held = matches!(&self.hold, Some(Hold::Boxes { moved: true, .. }));
        let (Some(area), false) = (self.place(id), held) else {
            return all;
        };
        let comes = self.moves.from(Key::Strip(id), 0., 1.);
        let results = self.board.results.get(&id).cloned().unwrap_or_default();
        let busy = self.busy(id).is_some();
        if results.all.len() > 1 && !busy {
            let count = results.all.len() as f32;
            let wide = count * THUMB + (count - 1.) * BETWEEN;
            let left = area.x + area.w / 2. - wide / 2.;
            for (n, made) in results.all.iter().enumerate() {
                let shown = self.own(&made.file, Look::Tiny, cx);
                let now = n == results.at;
                let x = left + n as f32 * (THUMB + BETWEEN);
                let y = area.y - ABOVE + 26. * (1. - comes);
                let around = now.then(|| {
                    div()
                        .absolute()
                        .inset(px(-4.5))
                        .rounded(px(16.5))
                        .border_2()
                        .border_color(theme::text())
                });
                all.push(
                    div()
                        .id(("version", n))
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .size(px(THUMB))
                        .rounded(px(12.))
                        .bg(theme::card())
                        .shadow(resting(1.))
                        .opacity(comes.clamp(0., 1.) * if now { 1. } else { 0.66 })
                        .occlude()
                        .cursor(CursorStyle::PointingHand)
                        .hover(|s| s.opacity(1.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |d, _, _, cx| d.turn_to(id, n, cx)))
                        .children(filled(&shown, 12.))
                        .children(around)
                        .into_any_element(),
                );
            }
        }
        let words = self.board.graph.is_words(id);
        if words || self.board.picture(id).is_some() {
            let side = ADD * (0.4 + 0.6 * comes);
            let x = area.x + area.w + layout::OFF * self.eye.k - side / 2. - 14. * (1. - comes);
            let y = area.y + area.h / 2. - side / 2.;
            let says = if words {
                tr!(
                    "用这句画一张；拖出去可以连到别的图",
                    "Create an image from this, or drag to connect it to another"
                )
            } else {
                tr!(
                    "接着改，另画一张；拖出去可以连到别的图",
                    "Change this into a new image, or drag to connect it to another"
                )
            };
            all.push(
                panel(side / 2.)
                    .id("go_on")
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .size(px(side))
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(comes.clamp(0., 1.))
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(theme::desk()))
                    .tooltip(tip(says))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |d, e, _, cx| d.press_out(id, e, cx)),
                    )
                    .child(icon(icons::ADD, 17., theme::text()))
                    .into_any_element(),
            );
        }
        all
    }

    // The links.

    fn lines(&self) -> Lines {
        let graph = &self.board.graph;
        // A box shared by several links need only look up its references once this frame.
        // On small boards the lookup is cheaper than allocating a table.
        let mut areas = HashMap::new();
        let mut area = |id| {
            let find = || graph.node(id).map(|node| layout::area(&self.board, node));
            if graph.links.len() <= 4 {
                find()
            } else {
                *areas.entry(id).or_insert_with(find)
            }
        };
        let links = graph.links.iter().filter_map(|l| {
            let ends = [layout::out(&area(l.from)?), layout::into(&area(l.to)?)];
            if outside(self.eye, self.room, ends) {
                return None;
            }
            let near = self.picked.contains(&l.from) || self.picked.contains(&l.to);
            let way = if self.busy(l.to).is_some() {
                Way::Flows
            } else if near || self.link == Some(*l) {
                Way::Hot
            } else {
                Way::Rests
            };
            Some((ends, way))
        });
        let since = self.moves.now.duration_since(self.began);
        Lines {
            eye: self.eye,
            links: links.collect(),
            since: since.as_secs_f32(),
        }
    }

    /// The link that is being pulled, which lies on the boxes. It goes to where it would be.
    fn wire(&self) -> Option<Lines> {
        let Some(Hold::Wire(wire)) = &self.hold else {
            return None;
        };
        let own = layout::area(&self.board, self.board.graph.node(wire.id)?);
        let to = self.aimed().and_then(|id| self.board.graph.node(id));
        let to = to.map_or(wire.at, |n| layout::into(&layout::area(&self.board, n)));
        Some(Lines {
            eye: self.eye,
            links: vec![([layout::out(&own), to], Way::Hot)],
            since: 0.,
        })
    }

    /// Links, the frame somebody pulls, and the ear for the mouse while it holds something.
    pub(super) fn ground(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (lines, me) = (self.lines(), cx.entity());
        let frame = match &self.hold {
            Some(Hold::Frame { from, to, .. }) => {
                Some(Area::between(self.eye.screen(*from), self.eye.screen(*to)))
            }
            _ => None,
        };
        let holds = self.hold.is_some();
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                lines.paint(window);
                if let Some(area) = frame {
                    let around =
                        Bounds::new(at((area.x, area.y)), gpui::size(px(area.w), px(area.h)));
                    let color = theme::hot();
                    window.paint_quad(gpui::fill(around, color.opacity(0.12)).corner_radii(px(6.)));
                }
                if holds {
                    let mover = me.clone();
                    window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx: &mut App| {
                        if phase.capture() {
                            mover.update(cx, |d, cx| d.drag(e, cx));
                        }
                    });
                    window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx: &mut App| {
                        if phase.capture() {
                            me.update(cx, |d, cx| d.release(e.position, true, cx));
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

/// The curve and its dashes stay in the hull of the ends and both controls.
fn outside(eye: View, (w, h): (f32, f32), ends: [(f32, f32); 2]) -> bool {
    // At the largest zoom the dots reach 7.5 px and four stroke widths are 17.5 px.
    // Leave room for antialiasing and rounding. Don't rely on that at huge coordinates.
    const MARGIN: f32 = 24.;
    if !(layout::ZOOM.0..=layout::ZOOM.1).contains(&eye.k)
        || !w.is_finite()
        || !h.is_finite()
        || w <= 0.
        || h <= 0.
    {
        return false;
    }
    let [a, b] = ends;
    let [c, d] = layout::bend(ends);
    let points = [a, b, c, d].map(|p| eye.screen(p));
    points.iter().all(|(x, y)| x.abs() <= 1e6 && y.abs() <= 1e6)
        && (points.iter().all(|p| p.0 < -MARGIN)
            || points.iter().all(|p| p.1 < -MARGIN)
            || points.iter().all(|p| p.0 > w + MARGIN)
            || points.iter().all(|p| p.1 > h + MARGIN))
}

/// A point on the way of a link, and which way that goes there.
fn on([a, d]: [(f32, f32); 2], [b, c]: [(f32, f32); 2], t: f32) -> (f32, f32) {
    let s = 1. - t;
    let of = |a: f32, b: f32, c: f32, d: f32| {
        s * s * s * a + 3. * s * s * t * b + 3. * s * t * t * c + t * t * t * d
    };
    (of(a.0, b.0, c.0, d.0), of(a.1, b.1, c.1, d.1))
}

impl Lines {
    fn paint(&self, window: &mut Window) {
        let k = self.eye.k;
        let wide = (1.75 * k).max(1.);
        // The ones that matter lie on the others.
        for way in [Way::Rests, Way::Hot, Way::Flows] {
            let color = match way {
                Way::Rests => theme::wire(),
                Way::Hot => theme::hot(),
                Way::Flows => theme::accent(),
            };
            for (ends, _) in self.links.iter().filter(|l| l.1 == way) {
                let [a, b] = ends.map(|e| self.eye.screen(e));
                let [c, d] = layout::bend(*ends).map(|e| self.eye.screen(e));
                let mut path = PathBuilder::stroke(px(wide));
                if way == Way::Flows {
                    self.dashes(&mut path, [a, b], [c, d]);
                } else {
                    path.move_to(at(a));
                    path.cubic_bezier_to(at(b), at(c), at(d));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
                for end in [a, b] {
                    dot(end, 3. * k.max(0.4), color, window);
                }
            }
        }
    }

    fn dashes(&self, path: &mut PathBuilder, ends: [(f32, f32); 2], bend: [(f32, f32); 2]) {
        const PARTS: u16 = 64;
        let k = self.eye.k.max(0.4);
        let (dash, gap) = (DASH.0 * k, DASH.1 * k);
        // They go on with the time, towards the end.
        let into = (self.since * FLOWS * k).rem_euclid(dash + gap);
        let mut draws = into < dash;
        let mut left = if draws { into } else { into - dash };
        let mut last = ends[0];
        path.move_to(at(last));
        for n in 1..=PARTS {
            let next = on(ends, bend, f32::from(n) / f32::from(PARTS));
            loop {
                let far = (next.0 - last.0).hypot(next.1 - last.1);
                let t = if far > left { left / far } else { 1. };
                let to = (
                    last.0 + (next.0 - last.0) * t,
                    last.1 + (next.1 - last.1) * t,
                );
                if draws {
                    path.line_to(at(to));
                } else {
                    path.move_to(at(to));
                }
                last = to;
                if far <= left {
                    left -= far;
                    break;
                }
                draws = !draws;
                left = if draws { dash } else { gap };
            }
        }
    }
}

fn dot((x, y): (f32, f32), r: f32, color: Hsla, window: &mut Window) {
    let around = Bounds::new(at((x - r, y - r)), gpui::size(px(2. * r), px(2. * r)));
    window.paint_quad(gpui::fill(around, color).corner_radii(px(r)));
}

#[cfg(test)]
mod link_tests {
    use super::*;

    #[test]
    fn links_can_cross_the_window_or_bend_back_into_it() {
        let room = (800., 600.);
        for k in [layout::ZOOM.0, 1., layout::ZOOM.1] {
            let eye = View { x: 90., y: -80., k };
            let gone = |a, b| outside(eye, room, [eye.world(a), eye.world(b)]);
            assert!(!gone((-100., 100.), (900., 300.)));
            assert!(!gone((200., 720.), (400., -100.)));
            assert!(!gone((-30., 200.), (-900., 300.)));
            assert!(!gone((1700., 200.), (830., 300.)));
            assert!(!gone((100., -1.), (200., -1.)));
            assert!(!gone((400., 601.), (400., 601.)));
            assert!(gone((-1200., 200.), (-1000., 300.)));
            assert!(gone((1900., 200.), (2000., 300.)));
            assert!(gone((100., -100.), (200., -100.)));
            assert!(gone((100., 700.), (200., 700.)));
        }
    }

    #[test]
    fn uncertain_geometry_is_left_to_the_painter() {
        let eye = View {
            x: 0.,
            y: 0.,
            k: 1.,
        };
        let room = (800., 600.);
        let ends = [(0., -100.), (200., -100.)];
        for x in [f32::NAN, f32::INFINITY, -1e8] {
            assert!(!outside(eye, room, [(x, -100.), ends[1]]));
            assert!(!outside(eye, (x, 600.), ends));
            assert!(!outside(View { k: x, ..eye }, room, ends));
        }
        assert!(!outside(eye, (0., 0.), ends));
    }
}

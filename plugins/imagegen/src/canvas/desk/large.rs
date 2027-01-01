//! A picture over all of the window: to look at, and to paint over the part of it that is to be another one.

use std::sync::Arc;

use gpui::{
    canvas, div, img, px, AnyElement, Bounds, CursorStyle, MouseButton, MouseDownEvent, ObjectFit,
    RenderImage,
};
use image::GrayImage;
use lang::{tr, Text};

use super::parts::{colored, filled, floating, panel, round, tip};
use super::shown::{self, Look, Shown};
use super::*;
use crate::canvas::icons;
use crate::canvas::paint::{self, Paint, Stroke};

/// How wide the brush is, in widths of the window's own points.
const BRUSHES: [f32; 3] = [14., 28., 52.];
/// The paint is shown this fine.
const FINE: u32 = 640;

/// Where the picture is.
#[derive(Clone, Debug, PartialEq)]
enum Of {
    /// The one a box shows.
    Node(Id),
    /// One of the library.
    File(PathBuf),
}

struct Painting {
    strokes: Vec<Stroke>,
    /// Which of the brushes it is.
    brush: usize,
    /// The strokes as they are seen, and that as the window has it.
    area: GrayImage,
    seen: Option<Arc<RenderImage>>,
    mouse: Option<Point<Pixels>>,
    /// The drawing that gets it. A new one if there is none.
    to: Option<Id>,
}

pub(super) struct Large {
    of: Of,
    size: (u32, u32),
    /// Where it comes from and goes back to.
    from: Option<Area>,
    leaves: bool,
    painting: Option<Painting>,
    /// What the painted part is to be.
    pub text: String,
    /// Where it is in the window.
    at: Area,
}

impl Large {
    pub fn paints(&self) -> bool {
        self.painting.is_some() && !self.leaves
    }

    /// The drawing that gets what is painted, or else the one it is made from, of which only one more is made.
    pub fn draws(&self) -> Result<Id, Option<Id>> {
        let to = self.painting.as_ref().and_then(|p| p.to);
        to.ok_or(match self.of {
            Of::Node(id) => Some(id),
            Of::File(_) => None,
        })
    }

    pub fn is_painted(&self) -> bool {
        self.painting
            .as_ref()
            .is_some_and(|p| !p.strokes.is_empty())
    }
}

impl Painting {
    fn new((w, h): (u32, u32), strokes: Vec<Stroke>, to: Option<Id>) -> Painting {
        let k = (FINE as f32 / w.max(h) as f32).min(1.);
        let of = |v: u32| ((v as f32 * k).round() as u32).max(1);
        let mut new = Painting {
            strokes,
            brush: 1,
            area: GrayImage::new(of(w), of(h)),
            seen: None,
            mouse: None,
            to,
        };
        new.again();
        new
    }

    /// Draws all of it once more.
    fn again(&mut self) {
        self.area = GrayImage::new(self.area.width(), self.area.height());
        for stroke in &self.strokes {
            paint::draw(&mut self.area, stroke, 0);
        }
    }
}

/// The paint in the accent's colour, with blue first.
fn colored_in(area: &GrayImage) -> Arc<RenderImage> {
    let picture = image::RgbaImage::from_fn(area.width(), area.height(), |x, y| {
        let there = u32::from(area.get_pixel(x, y).0[0]);
        image::Rgba([0x2d, 0x55, 0xe8, (there * 135 / 255) as u8])
    });
    shown::image(picture)
}

impl Desk {
    pub(super) fn enlarge(&mut self, id: Id, cx: &mut Context<Self>) {
        let size = match self.board.graph.node(id).map(|n| &n.kind) {
            Some(Kind::Picture(given)) => given.file.as_ref().map(|_| given.size),
            _ => self.made(id).map(|m| m.size),
        };
        let Some(size) = size else { return };
        let from = self.place(id);
        self.show_large(Of::Node(id), size, from, cx);
    }

    pub(super) fn look_at_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let item = self.shelf.all.iter().find(|i| i.path == path);
        if let Some(size) = item.map(|i| i.size) {
            self.show_large(Of::File(path), size, None, cx);
        }
    }

    fn show_large(&mut self, of: Of, size: (u32, u32), from: Option<Area>, cx: &mut Context<Self>) {
        (self.menu, self.hold) = (None, None);
        self.end_typing(cx);
        self.moves.forget(|k| *k == Key::Large);
        self.large = Some(Large {
            of,
            size: (size.0.max(1), size.1.max(1)),
            from,
            leaves: false,
            painting: None,
            text: String::new(),
            at: Area::default(),
        });
        cx.notify();
    }

    /// It goes back to where it came from.
    pub(super) fn leave_large(&mut self, cx: &mut Context<Self>) {
        let from = match self.large.as_ref().map(|l| &l.of) {
            Some(Of::Node(id)) => self.place(*id),
            _ => None,
        };
        if let Some(large) = &mut self.large {
            (large.leaves, large.from) = (true, from);
        }
        self.drop_paint(cx);
        cx.notify();
    }

    fn drop_paint(&mut self, cx: &mut Context<Self>) {
        let painting = self.large.as_mut().and_then(|l| l.painting.take());
        if let Some(seen) = painting.and_then(|p| p.seen) {
            cx.drop_image(seen, None);
        }
    }

    /// Another one of the pictures of the same drawing.
    pub(super) fn turn_large(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(Of::Node(id)) = self.large.as_ref().map(|l| l.of.clone()) else {
            return;
        };
        let Some(r) = self.board.results.get(&id) else {
            return;
        };
        let to = if on { r.at + 1 } else { r.at.saturating_sub(1) };
        self.turn_to(id, to, cx);
        if let (Some(size), Some(large)) = (self.made(id).map(|m| m.size), &mut self.large) {
            large.size = size;
        }
    }

    // The paint.

    pub(super) fn begin_paint(&mut self, cx: &mut Context<Self>) {
        self.paint_with(Vec::new(), None, cx);
    }

    /// `to` is the drawing that has these strokes.
    fn paint_with(&mut self, strokes: Vec<Stroke>, to: Option<Id>, cx: &mut Context<Self>) {
        self.end_typing(cx);
        if let Some(large) = &mut self.large {
            large.painting = Some(Painting::new(large.size, strokes, to));
        }
        cx.notify();
    }

    /// Opens what is painted for a drawing, on the picture it is painted on.
    pub(super) fn paint_again(&mut self, to: Id, cx: &mut Context<Self>) {
        let Some(draw) = self.board.graph.draw(to).cloned() else {
            return;
        };
        let Some(from) = self.board.graph.references(to).first().copied() else {
            return;
        };
        let paint = draw.paint.unwrap_or_default();
        // On another picture than it was made for it means nothing.
        let strokes = if self.board.picture(from) == Some(paint.of.as_str()) {
            paint.strokes
        } else {
            Vec::new()
        };
        self.enlarge(from, cx);
        if let Some(large) = &mut self.large {
            large.text = draw.text;
        }
        self.paint_with(strokes, Some(to), cx);
    }

    /// A place in the window, in widths of the picture.
    fn on_picture(&self, at: Point<Pixels>) -> Option<(f32, f32)> {
        let a = self.large.as_ref()?.at;
        let of = |v: Pixels, from: f32| (f32::from(v) - from) / a.w;
        (a.w > 0.).then(|| (of(at.x, a.x), of(at.y, a.y)))
    }

    fn press_paint(&mut self, e: &MouseDownEvent, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.menu = None;
        let at = self.on_picture(e.position);
        let Some((large, at)) = self.large.as_mut().zip(at) else {
            return;
        };
        let wide = large.at.w;
        if let Some(p) = &mut large.painting {
            p.strokes.push(Stroke {
                r: (BRUSHES[p.brush] / wide).min(1.),
                points: vec![at],
            });
            self.hold = Some(Hold::Paint);
            self.stroke_goes(e.position, cx);
        }
    }

    /// The mouse moved, with or without the brush on the picture.
    pub(super) fn stroke_goes(&mut self, to: Point<Pixels>, cx: &mut Context<Self>) {
        let at = self.on_picture(to);
        let draws = matches!(self.hold, Some(Hold::Paint));
        let painting = self.large.as_mut().and_then(|l| l.painting.as_mut());
        let (Some(p), Some(at)) = (painting, at) else {
            return;
        };
        p.mouse = Some(to);
        cx.notify();
        let Some(stroke) = p.strokes.last_mut().filter(|_| draws) else {
            return;
        };
        let last = stroke.points.len() - 1;
        let from = stroke.points[last];
        // Finer than this nobody sees.
        let far = (at.0 - from.0).hypot(at.1 - from.1) > stroke.r * 0.12;
        if far {
            stroke.points.push(at);
        }
        if far || last == 0 {
            paint::draw(&mut p.area, stroke, last);
            if let Some(old) = p.seen.take() {
                cx.drop_image(old, None);
            }
        }
    }

    pub(super) fn paint_back(&mut self, cx: &mut Context<Self>) {
        let painting = self.large.as_mut().and_then(|l| l.painting.as_mut());
        if let Some(p) = painting {
            p.strokes.pop();
            p.again();
            if let Some(old) = p.seen.take() {
                cx.drop_image(old, None);
            }
            cx.notify();
        }
    }

    /// A drawing in which what is painted over is what is said, and all else as it is.
    pub(super) fn send_paint(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(large) = &self.large else { return };
        let Some(p) = &large.painting else { return };
        if p.strokes.is_empty() {
            return self.say(
                Text::new(
                    "先在图上涂出要改的地方",
                    "First paint over what you want to change",
                ),
                cx,
            );
        }
        if text.is_empty() {
            return self.say(
                Text::new(
                    "再写一句涂过的地方要变成什么",
                    "Now describe what the painted area should become",
                ),
                cx,
            );
        }
        let Of::Node(from) = large.of else { return };
        let (strokes, to) = (p.strokes.clone(), p.to);
        let Some(of) = self.board.picture(from).map(String::from) else {
            return;
        };
        let paint = Some(Paint { of, strokes });
        let to = match to.filter(|to| self.board.graph.draw(*to).is_some()) {
            Some(to) => {
                self.keep(cx);
                Some(to)
            }
            None => self.go_on(from, String::new(), None, cx),
        };
        let Some(id) = to else { return };
        if let Some(draw) = self.board.graph.draw_mut(id) {
            (draw.text, draw.paint) = (text, paint);
            // One that cannot is not asked.
            if !draw.params().can() {
                draw.take_model(Lane::Gemini, crate::api::GEMINI_MODELS[0].0);
            }
        }
        self.pick(id);
        self.changed(cx);
        self.leave_large(cx);
        self.reveal(id);
        window.focus(&self.field.focus_handle(cx), cx);
        self.draw(id, cx);
    }

    // How it is seen.

    /// The part of the window for the picture.
    fn stage(&self, versions: bool, paints: bool) -> Area {
        let (w, h) = self.room;
        let top = if paints { 70. } else { 46. };
        let below = match (paints, versions) {
            (true, _) => 104.,
            (_, true) => 150.,
            _ => 92.,
        };
        Area {
            x: 40.,
            y: top,
            w: (w - 80.).max(100.),
            h: (h - top - below).max(100.),
        }
    }

    pub(super) fn show_large_one(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let large = self.large.as_ref()?;
        let (of, size, from) = (large.of.clone(), large.size, large.from);
        let leaves = large.leaves;
        let t = self
            .moves
            .from(Key::Large, 0., if leaves { 0. } else { 1. });
        if leaves && t < 0.03 {
            self.large = None;
            self.moves.forget(|k| *k == Key::Large);
            return None;
        }
        let path = match &of {
            Of::Node(id) => self.own_file(*id),
            Of::File(path) => Some(path.clone()),
        };
        let Some(path) = path else {
            self.large = None;
            return None;
        };
        let small = match of {
            Of::Node(_) => Look::Small,
            Of::File(_) => Look::Tiny,
        };
        let shown = match self.picture(&path, Look::Large, cx) {
            // As long as it is read, the small one is there.
            Shown::Reading => self.picture(&path, small, cx),
            shown => shown,
        };
        let results = match &of {
            Of::Node(id) => self
                .board
                .results
                .get(id)
                .filter(|r| r.all.len() > 1)
                .cloned(),
            Of::File(_) => None,
        };
        let paints = self.large.as_ref().is_some_and(|l| l.painting.is_some());
        let room = self.stage(results.is_some(), paints);
        let shape = (size.0 as f32, size.1 as f32);
        let end = room.holds(shape);
        // Not larger than twice its own size: that only shows its dots.
        let most = (2. * shape.0 / end.w).min(1.);
        let end = Area {
            x: end.x + end.w * (1. - most) / 2.,
            y: end.y + end.h * (1. - most) / 2.,
            w: end.w * most,
            h: end.h * most,
        };
        let start = from.unwrap_or_else(|| {
            let less = end.w.min(end.h) * 0.06;
            end.grown(-less)
        });
        let mix = |a: f32, b: f32| a + (b - a) * t;
        let area = Area {
            x: mix(start.x, end.x),
            y: mix(start.y, end.y),
            w: mix(start.w, end.w),
            h: mix(start.h, end.h),
        };
        if let Some(large) = &mut self.large {
            large.at = area;
        }
        let there = t.clamp(0., 1.);
        // One that has a place on the canvas goes back there, and does not fade.
        let alone = from.is_none();
        let round_by = mix(16., 18.);
        let picture = match &shown {
            Shown::There(image) => Some(
                img(image.clone())
                    .size_full()
                    .rounded(px(round_by))
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
            ),
            Shown::Bad => Some(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(theme::faint())
                    .child(tr!("这张图读不了", "This image can’t be read"))
                    .into_any_element(),
            ),
            Shown::Reading => None,
        };
        let paint = self.paint_seen(cx);
        let picture = div()
            .id("large_picture")
            .absolute()
            .left(px(area.x))
            .top(px(area.y))
            .w(px(area.w))
            .h(px(area.h))
            .rounded(px(round_by))
            .bg(theme::card())
            .shadow(floating())
            .when(alone, |s| s.opacity(there))
            .children(picture)
            .children(paint)
            .when(paints, |s| {
                s.cursor(CursorStyle::Crosshair)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|d, e, _, cx| d.press_paint(e, cx)),
                    )
                    .on_mouse_move(cx.listener(|d, e: &gpui::MouseMoveEvent, _, cx| {
                        if d.hold.is_none() {
                            d.stroke_goes(e.position, cx);
                        }
                    }))
            })
            .when(!paints, |s| {
                s.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            });
        let versions = results
            .filter(|_| !paints)
            .map(|r| self.versions(&of, &r, cx));
        let bar = if paints {
            self.brushes(cx)
        } else {
            self.large_bar(&of, &path, cx)
        };
        let ring = self.brush_ring(area);
        let all = div()
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|d, _, _, cx| {
                    // Beside the picture somebody who paints only slipped.
                    if !d.large.as_ref().is_some_and(Large::paints) {
                        d.leave_large(cx);
                    }
                }),
            )
            .child(div().absolute().inset_0().bg(theme::stage()).opacity(there))
            .child(picture)
            .children(ring)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .opacity(if leaves { there * there } else { there })
                    .children(versions)
                    .child(bar),
            );
        Some(all.into_any_element())
    }

    fn paint_seen(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let _ = cx;
        let p = self.large.as_mut()?.painting.as_mut()?;
        if p.strokes.is_empty() {
            return None;
        }
        let area = &p.area;
        let seen = p.seen.get_or_insert_with(|| colored_in(area)).clone();
        let all = img(seen)
            .absolute()
            .inset_0()
            .size_full()
            .rounded(px(18.))
            .object_fit(ObjectFit::Fill);
        Some(all.into_any_element())
    }

    /// How wide the brush is, around the mouse.
    fn brush_ring(&self, area: Area) -> Option<AnyElement> {
        let p = self.large.as_ref()?.painting.as_ref()?;
        let mouse = p.mouse?;
        let (x, y) = (f32::from(mouse.x), f32::from(mouse.y));
        if !area.has((x, y)) {
            return None;
        }
        let r = BRUSHES[p.brush];
        let around = Bounds::new(
            super::stage::at((x - r, y - r)),
            gpui::size(px(2. * r), px(2. * r)),
        );
        let ring = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                for (by, color) in [(0., gpui::black().opacity(0.35)), (1., gpui::white())] {
                    let inner = around.inset(px(by));
                    let ring = gpui::outline(inner, color, gpui::BorderStyle::Solid);
                    window.paint_quad(ring.corner_radii(px(r - by)));
                }
            },
        );
        Some(ring.absolute().size_full().into_any_element())
    }

    fn versions(&mut self, of: &Of, r: &Results, cx: &mut Context<Self>) -> AnyElement {
        let mut all = Vec::new();
        let Of::Node(id) = *of else {
            return div().into_any_element();
        };
        for (n, made) in r.all.iter().enumerate() {
            let shown = self.own(&made.file, Look::Tiny, cx);
            let now = n == r.at;
            let size = made.size;
            all.push(
                div()
                    .id(("large_version", n))
                    .relative()
                    .size(px(44.))
                    .rounded(px(11.))
                    .bg(theme::fill())
                    .opacity(if now { 1. } else { 0.6 })
                    .hover(|s| s.opacity(1.))
                    .cursor(CursorStyle::PointingHand)
                    .on_click(cx.listener(move |d, _, _, cx| {
                        d.turn_to(id, n, cx);
                        if let Some(large) = &mut d.large {
                            large.size = size;
                        }
                    }))
                    .children(filled(&shown, 11.))
                    .children(now.then(|| {
                        div()
                            .absolute()
                            .inset(px(-4.))
                            .rounded(px(15.))
                            .border_2()
                            .border_color(theme::text())
                    })),
            );
        }
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(84.))
            .flex()
            .justify_center()
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(all),
            )
            .into_any_element()
    }

    fn large_bar(&self, of: &Of, path: &Path, cx: &mut Context<Self>) -> AnyElement {
        let file = match of {
            Of::Node(id) => self.file_of(*id),
            Of::File(path) => Some(path.clone()),
        };
        let node = match of {
            Of::Node(id) => Some(*id),
            Of::File(_) => None,
        };
        let mut all = Vec::new();
        if let Some(file) = file.clone() {
            let liked = self.likes(&file);
            let (data, says, color) = if liked {
                (
                    icons::LIKED,
                    tr!("取消收藏", "Remove from favorites"),
                    theme::accent(),
                )
            } else {
                (icons::HEART, tr!("收藏", "Add to favorites"), theme::text())
            };
            let files = [file];
            all.push(
                colored("large_like", data, 36., says, color)
                    .on_click(cx.listener(move |d, _, _, cx| d.like(&files, cx))),
            );
        }
        match (node, file.clone()) {
            (Some(_), _) => all.push(
                round(
                    "large_paint",
                    icons::BRUSH,
                    36.,
                    tr!("涂出一处，只改那里", "Paint an area to change only that"),
                )
                .on_click(cx.listener(|d, _, _, cx| d.begin_paint(cx))),
            ),
            (None, Some(file)) => all.push(
                round(
                    "large_add",
                    icons::ADD,
                    36.,
                    tr!("放到画布上，接着改", "Add to canvas to change it"),
                )
                .on_click(cx.listener(move |d, _, _, cx| {
                    d.large = None;
                    d.add_files(vec![file.clone()], None, None, cx);
                })),
            ),
            _ => {}
        }
        let copied = path.to_path_buf();
        all.push(
            round(
                "large_copy",
                icons::COPY,
                36.,
                tr!("复制图片", "Copy image"),
            )
            .on_click(cx.listener(move |d, _, _, cx| d.copy_picture(Some(copied.clone()), cx))),
        );
        if let Some(file) = file {
            all.push(
                round(
                    "large_file",
                    icons::FOLDER,
                    36.,
                    tr!("在文件夹里看", "Show in folder"),
                )
                .on_click(cx.listener(move |d, _, _, cx| d.show_file(Some(file.clone()), cx))),
            );
        }
        all.push(
            round(
                "large_close",
                icons::CLOSE,
                36.,
                tr!("关上（Esc）", "Close (Esc)"),
            )
            .on_click(cx.listener(|d, _, _, cx| d.leave_large(cx))),
        );
        bottom(20., panel(24.).h(px(48.)).children(all))
    }

    /// The brushes, at the top while somebody paints. What the paint is to be is said in the box.
    fn brushes(&self, cx: &mut Context<Self>) -> AnyElement {
        let painting = self.large.as_ref().and_then(|l| l.painting.as_ref());
        let Some(p) = painting else {
            return div().into_any_element();
        };
        let sizes = BRUSHES.iter().enumerate().map(|(n, _)| {
            let now = p.brush == n;
            let dot = 7. + 6. * n as f32;
            div()
                .id(("brush", n))
                .size(px(36.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(18.))
                .when(now, |s| s.bg(theme::fill()))
                .hover(|s| s.bg(theme::fill()))
                .cursor(CursorStyle::PointingHand)
                .tooltip(tip([
                    tr!("细", "Thin"),
                    tr!("中", "Medium"),
                    tr!("粗", "Thick"),
                ][n]))
                .on_click(cx.listener(move |d, _, _, cx| {
                    let painting = d.large.as_mut().and_then(|l| l.painting.as_mut());
                    if let Some(p) = painting {
                        p.brush = n;
                    }
                    cx.notify();
                }))
                .child(div().size(px(dot)).rounded(px(dot / 2.)).bg(if now {
                    theme::text()
                } else {
                    theme::pale()
                }))
        });
        let any = !p.strokes.is_empty();
        let back = any.then(|| {
            round(
                "paint_back",
                icons::BACK,
                36.,
                tr!("退回一笔（Ctrl+Z）", "Undo stroke (Ctrl+Z)"),
            )
            .on_click(cx.listener(|d, _, _, cx| d.paint_back(cx)))
        });
        let said = (!any).then(|| {
            div()
                .pl(px(8.))
                .pr(px(6.))
                .text_color(theme::faint())
                .child(tr!("涂出要改的地方", "Paint over what to change"))
        });
        let bar = panel(24.)
            .h(px(48.))
            .children(sizes)
            .children(said)
            .children(back)
            .child(
                round(
                    "paint_close",
                    icons::CLOSE,
                    36.,
                    tr!("不涂了（Esc）", "Cancel painting (Esc)"),
                )
                .on_click(cx.listener(|d, _, _, cx| {
                    d.drop_paint(cx);
                    cx.notify();
                })),
            );
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(12.))
            .flex()
            .justify_center()
            .child(
                bar.px(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
            )
            .into_any_element()
    }

    #[cfg(test)]
    pub(super) fn painted_for_look(&mut self, cx: &mut Context<Self>) {
        if let Some(large) = &mut self.large {
            let points = (0..40).map(|n| n as f32 / 40.);
            let points =
                points.map(|t| (0.62 + 0.1 * t, 0.384 - 0.108 * t + 0.006 * (t * 9.).sin()));
            let stroke = Stroke {
                r: 0.045,
                points: points.collect(),
            };
            large.painting = Some(Painting::new(large.size, vec![stroke], None));
            large.text = tr!("换成一道蓝色刻度", "Make the mark blue").into();
        }
        cx.notify();
    }

    /// The person wants out: of the paint first.
    pub(super) fn step_out(&mut self, cx: &mut Context<Self>) {
        if self.large.as_ref().is_some_and(Large::paints) {
            self.drop_paint(cx);
            cx.notify();
        } else {
            self.leave_large(cx);
        }
    }
}

fn bottom(by: f32, bar: gpui::Div) -> AnyElement {
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom(px(by))
        .flex()
        .justify_center()
        .child(
            bar.px(px(6.))
                .flex()
                .items_center()
                .gap(px(2.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
        )
        .into_any_element()
}

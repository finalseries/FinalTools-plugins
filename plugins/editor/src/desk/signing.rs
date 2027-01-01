//! What a PDF has besides its pages: the signatures that are kept, the pad to write one on, and the buttons beside what
//! is chosen.

use gpui::{fill, img, point, AnyElement, Bounds, MouseButton, PathBuilder, Pixels, Point};
use hayro::kurbo::{BezPath, Cap, Join, Stroke};
use hayro::vello_cpu::color::palette::css::BLACK;
use hayro::vello_cpu::{Pixmap, RenderContext, Resources};
use lang::tr;

use super::menus::{floating, line, Menu};
use super::tools::icon;
use super::*;
use crate::icons;
use crate::pdf::{Chosen, NoteKind, MARKERS};

/// The pad to write a signature on.
pub(super) const PAD: (f32, f32) = (380., 170.);
/// How wide the pen is there.
const PEN: f32 = 2.6;
/// The colours words can have on a page.
const INKS: [u32; 5] = [0x000000, 0xd22c2c, 0x1f5fd0, 0x1a7f3c, 0x7a7a7a];

/// What was drawn on the pad: lines, each from where the mouse went down to where it went up.
#[derive(Default)]
pub(super) struct Ink {
    lines: Vec<Vec<(f32, f32)>>,
    down: bool,
    bounds: Bounds<Pixels>,
}

/// A line through points, rounded between them.
fn smooth(points: &[(f32, f32)], mut to: impl FnMut((f32, f32), (f32, f32))) {
    for (i, p) in points.iter().enumerate().skip(1) {
        let a = points[i - 1];
        let last = i + 1 == points.len();
        let middle = ((a.0 + p.0) / 2., (a.1 + p.1) / 2.);
        to(a, if last { *p } else { middle });
    }
}

impl Ink {
    /// Where it was drawn on the pad: left, top, wide and high. None when that is too little for a signature.
    fn area(&self) -> Option<(f32, f32, f32, f32)> {
        let all = || self.lines.iter().flatten();
        let least = |f: fn(&(f32, f32)) -> f32| all().map(f).fold(f32::MAX, f32::min);
        let most = |f: fn(&(f32, f32)) -> f32| all().map(f).fold(f32::MIN, f32::max);
        let (x0, y0) = (least(|p| p.0) - PEN, least(|p| p.1) - PEN);
        let (w, h) = (most(|p| p.0) + PEN - x0, most(|p| p.1) + PEN - y0);
        (w >= 8. || h >= 8.).then_some((x0, y0, w, h))
    }

    /// A PNG of it, as large as what was drawn.
    pub(super) fn png(&self) -> Option<Vec<u8>> {
        let (x0, y0, w, h) = self.area()?;
        let fine = 4.;
        let (w, h) = ((w * fine).ceil() as u16, (h * fine).ceil() as u16);
        let at = |p: (f32, f32)| (f64::from((p.0 - x0) * fine), f64::from((p.1 - y0) * fine));
        let mut context = RenderContext::new(w, h);
        context.set_paint(BLACK);
        let pen = Stroke::new(f64::from(PEN * fine));
        context.set_stroke(pen.with_caps(Cap::Round).with_join(Join::Round));
        for points in &self.lines {
            let Some(first) = points.first() else {
                continue;
            };
            let mut path = BezPath::new();
            path.move_to(at(*first));
            if points.len() == 1 {
                path.line_to(at((first.0 + 0.1, first.1)));
            }
            smooth(points, |by, to| path.quad_to(at(by), at(to)));
            context.stroke_path(&path);
        }
        context.flush();
        let mut pixels = Pixmap::new(w, h);
        context.render_with(&mut pixels, &mut Resources::default(), Default::default());
        pixels.into_png().ok()
    }

    fn add(&mut self, at: Point<Pixels>) {
        let p = at - self.bounds.origin;
        let p = (
            f32::from(p.x).clamp(0., PAD.0),
            f32::from(p.y).clamp(0., PAD.1),
        );
        if let Some(line) = self.lines.last_mut() {
            let far = |q: &(f32, f32)| (p.0 - q.0).abs() + (p.1 - q.1).abs() > 1.5;
            if line.last().is_none_or(far) {
                line.push(p);
            }
        }
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window) {
        self.bounds = bounds;
        for points in &self.lines {
            let at = |p: (f32, f32)| bounds.origin + point(px(p.0), px(p.1));
            let Some(first) = points.first() else {
                continue;
            };
            if points.len() == 1 {
                let dot = px(PEN / 2.);
                let area = Bounds::from_corners(
                    at(*first) - point(dot, dot),
                    at(*first) + point(dot, dot),
                );
                window.paint_quad(fill(area, gpui::black()).corner_radii(dot));
                continue;
            }
            let mut path = PathBuilder::stroke(px(PEN));
            path.move_to(at(*first));
            smooth(points, |by, to| path.curve_to(at(to), at(by)));
            if let Ok(path) = path.build() {
                window.paint_path(path, gpui::black());
            }
        }
    }
}

impl Desk {
    fn hold(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        if let Page::Pdf(view) = &self.page {
            if !view.update(cx, |v, cx| v.hold(bytes, true, cx)) {
                self.warn(NO_PICTURE);
            }
        }
    }

    pub(super) fn signatures(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let kept = cx.global::<Shared>().store.signatures();
        let mut all: Vec<_> = kept
            .into_iter()
            .enumerate()
            .map(|(i, path)| {
                let (one, two) = (path.clone(), path.clone());
                let picture = img(path)
                    .max_w_full()
                    .max_h(px(48.))
                    .object_fit(gpui::ObjectFit::Contain);
                // Ink is black, so it is on paper in the dark, too.
                let card = div()
                    .id(("signature", i))
                    // Not as wide as the picture is by itself.
                    .min_w_0()
                    .flex_1()
                    .h(px(60.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(theme::line())
                    .bg(gpui::white())
                    .cursor_pointer()
                    .hover(|d| d.border_color(theme::accent()))
                    .on_click(cx.listener(move |desk, _, window, cx| {
                        desk.menu = None;
                        let bytes = std::fs::read(&one).unwrap_or_default();
                        desk.hold(&bytes, cx);
                        desk.focus_page(window, cx);
                        cx.notify();
                    }))
                    .child(picture);
                let gone = self.button(
                    ("no signature", i),
                    tr!("不再保留", "Remove"),
                    false,
                    cx,
                    move |_, _, _| {
                        let _ = std::fs::remove_file(&two);
                    },
                );
                let gone = gone.child(icon(icons::CLOSE).size(px(13.)));
                let row = div().flex().items_center().gap(px(2.)).pb(px(5.));
                row.child(card).child(gone).into_any_element()
            })
            .collect();
        if !all.is_empty() {
            all.push(line());
        }
        let x = self.menu.map_or(8., |m| m.1);
        let draw = self.choice(
            "draw",
            tr!("手写一个签名…", "Draw a Signature…"),
            false,
            cx,
            move |d, _, _| {
                d.ink = Ink::default();
                d.menu = Some((Menu::Draw, x));
            },
        );
        all.push(draw.child(icon(icons::DRAW)).into_any_element());
        let read = self.choice(
            "read",
            tr!("用签名的图片…", "Use an Image…"),
            false,
            cx,
            |d, w, cx| d.ask_signature(w, cx),
        );
        all.push(read.child(icon(icons::PICTURE)).into_any_element());
        all
    }

    fn ask_signature(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr!("选择签名图片", "Choose Signature").into()),
        });
        cx.spawn_in(window, async move |desk, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                let _ = desk.update_in(cx, |desk, window, cx| {
                    let Some(path) = paths.into_iter().next() else {
                        return;
                    };
                    desk.read_picture(path, window, cx, |desk, bytes, cx| match crate::photo::ink(
                        &bytes,
                    ) {
                        Some(png) => {
                            cx.global::<Shared>().store.sign(&png);
                            desk.hold(&png, cx);
                        }
                        None => desk.warn(NO_PICTURE),
                    });
                });
            }
        })
        .detach();
    }

    /// The pad to write a signature on.
    pub(super) fn pad(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let me = cx.entity();
        let paper = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| me.update(cx, |d, _| d.ink.paint(bounds, window)),
        );
        let paper = div()
            .id("pad")
            .relative()
            .w(px(PAD.0))
            .h(px(PAD.1))
            .rounded(px(6.))
            .border_1()
            .border_color(theme::line())
            .bg(gpui::white())
            .cursor(gpui::CursorStyle::Crosshair)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|d, e: &gpui::MouseDownEvent, _, cx| {
                    d.ink.down = true;
                    d.ink.lines.push(Vec::new());
                    d.ink.add(e.position);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|d, e: &gpui::MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left) && d.ink.down {
                    d.ink.add(e.position);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|d, _, _, _| d.ink.down = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|d, _, _, _| d.ink.down = false),
            )
            // The line one writes on.
            .child(
                div()
                    .absolute()
                    .left(px(24.))
                    .right(px(24.))
                    .bottom(px(44.))
                    .h(px(1.))
                    .bg(gpui::rgb(0xd5dae1)),
            )
            .child(paper.absolute().inset_0());
        let empty = self.ink.area().is_none();
        let hint = if self.ink.lines.is_empty() {
            tr!("按住鼠标在上面写", "Hold the mouse button and write")
        } else {
            ""
        };
        let clear = self.button("clear", "", false, cx, |d, _, _| d.ink.lines.clear());
        let done = self.button("sign", "", !empty, cx, |d, w, cx| {
            let Some(png) = d.ink.png() else { return };
            cx.global::<Shared>().store.sign(&png);
            d.menu = None;
            d.hold(&png, cx);
            d.focus_page(w, cx);
        });
        let below = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .pt(px(6.))
            .child(
                div()
                    .flex_1()
                    .px(px(6.))
                    .text_color(theme::faint())
                    .child(hint),
            )
            .child(clear.px(px(12.)).child(tr!("重写", "Clear")))
            .child(
                done.px(px(14.))
                    .bg(theme::button().opacity(if empty { 0.4 } else { 1. }))
                    .text_color(gpui::white())
                    .child(tr!("用这个签名", "Use Signature")),
            );
        let close = self.button("no pad", "", false, cx, |d, w, cx| {
            d.menu = None;
            d.focus_page(w, cx);
        });
        let above = div()
            .flex()
            .items_center()
            .pb(px(4.))
            .child(
                div()
                    .flex_1()
                    .px(px(6.))
                    .child(tr!("手写签名", "Draw a Signature")),
            )
            .child(close.child(icon(icons::CLOSE)));
        vec![
            above.into_any_element(),
            paper.into_any_element(),
            below.into_any_element(),
        ]
    }

    /// The buttons beside what is chosen on a page.
    pub(super) fn paper_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Page::Pdf(view) = &self.page else {
            return None;
        };
        let view = view.clone();
        // What was found is chosen, too, but nobody wants buttons there.
        let finding = self.entry.is_some();
        let (chosen, at, room, free) = view.update(cx, |v, _| {
            let (chosen, at) = v
                .chosen()
                .filter(|c| !finding || !matches!(c.0, Chosen::Text))?;
            let room = v.room();
            Some((chosen, at, room, !v.locked()))
        })?;
        if at.bottom() < room.top() || at.top() > room.bottom() {
            return None;
        }
        type Act = Rc<dyn Fn(&mut PdfView, &mut Context<PdfView>)>;
        let on = |act: Act| {
            let view = view.clone();
            move |d: &mut Desk, w: &mut Window, cx: &mut Context<Desk>| {
                view.update(cx, |v, cx| act(v, cx));
                d.focus_page(w, cx);
            }
        };
        let mut all: Vec<AnyElement> = Vec::new();
        let part = || {
            let line = div().w(px(1.)).h(px(14.)).mx(px(3.)).bg(theme::line());
            line.into_any_element()
        };
        let words = |id: &'static str, words: &'static str, act: Act, cx: &mut Context<Self>| {
            let button = self.button(id, "", false, cx, on(act));
            button
                .h(px(24.))
                .px(px(7.))
                .text_size(px(12.))
                .child(words)
                .into_any_element()
        };
        let markers = |cx: &mut Context<Self>| -> Vec<AnyElement> {
            let dots = MARKERS.iter().enumerate().map(|(i, &color)| {
                let act = on(Rc::new(move |v, cx| v.mark(color, cx)));
                self.round(("marker", i), shade(color), false, cx, act)
            });
            dots.collect()
        };
        match &chosen {
            Chosen::Text => {
                all.push(words(
                    "copy",
                    tr!("复制", "Copy"),
                    Rc::new(|v, cx| v.copy(cx)),
                    cx,
                ));
                if free {
                    all.push(part());
                    all.extend(markers(cx));
                }
            }
            Chosen::Note(NoteKind::Mark, _) => {
                all.extend(markers(cx));
                all.push(part());
            }
            Chosen::Note(_, Some(look)) | Chosen::Typing(look) => {
                let step =
                    |id: &'static str, face: &'static str, by: f64, cx: &mut Context<Self>| {
                        let act: Act = Rc::new(move |v, cx| {
                            v.restyle(
                                |l| l.size = (l.size + by * (l.size / 14.).ceil()).clamp(5., 200.),
                                cx,
                            )
                        });
                        self.button(id, "", false, cx, on(act))
                            .h(px(24.))
                            .min_w(px(24.))
                            .child(icon(face).size(px(14.)))
                            .into_any_element()
                    };
                all.push(step("less", icons::MINUS, -1., cx));
                let size = div()
                    .min_w(px(22.))
                    .text_center()
                    .child(format!("{:.0}", look.size));
                all.push(size.into_any_element());
                all.push(step("more", icons::PLUS, 1., cx));
                all.push(part());
                let dots = INKS.iter().enumerate().map(|(i, &ink)| {
                    let color = [ink >> 16, ink >> 8 & 255, ink & 255].map(|c| f64::from(c) / 255.);
                    let same = look
                        .color
                        .iter()
                        .zip(color)
                        .all(|(a, b)| (a - b).abs() < 0.01);
                    let act = on(Rc::new(move |v, cx| v.restyle(|l| l.color = color, cx)));
                    self.round(("ink", i), shade(color), same, cx, act)
                });
                all.extend(dots);
                all.push(part());
            }
            Chosen::Changing => {
                all.push(words(
                    "done",
                    tr!("确定", "OK"),
                    Rc::new(|v, cx| v.settle(cx)),
                    cx,
                ));
                all.push(words(
                    "cancel",
                    tr!("取消", "Cancel"),
                    Rc::new(|v, cx| v.cancel(cx)),
                    cx,
                ));
            }
            Chosen::Note(..) => {}
        }
        if matches!(chosen, Chosen::Note(..)) {
            all.push(words(
                "delete",
                tr!("删除", "Delete"),
                Rc::new(|v, cx| v.remove(cx)),
                cx,
            ));
        }
        if let Chosen::Typing(_) = chosen {
            all.push(words(
                "done",
                tr!("完成", "Done"),
                Rc::new(|v, cx| v.settle(cx)),
                cx,
            ));
        }
        // Above it where there is room, else below; the bounds are those of the window.
        let up = f32::from(at.top() - room.top());
        let y = if up > 44. {
            up - 40.
        } else {
            f32::from(at.bottom() - room.top()) + 8.
        };
        let y = y.min(f32::from(room.size.height) - 40.);
        let beside = view.read(cx).beside();
        let x = f32::from(at.left() - room.left())
            .clamp(6., (f32::from(room.size.width) - 260.).max(6.));
        let strip = floating().left(px(x + beside)).top(px(y)).children(all);
        Some(strip.into_any_element())
    }

    /// A colour to choose beside something on a page.
    fn round(
        &self,
        id: impl Into<gpui::ElementId>,
        color: Hsla,
        on: bool,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Window, &mut Context<Desk>) + 'static,
    ) -> AnyElement {
        let dot = div().size(px(14.)).rounded_full().bg(color).border_1();
        self.button(id, "", on, cx, act)
            .h(px(24.))
            .min_w(px(22.))
            .child(dot.border_color(theme::line()))
            .into_any_element()
    }
}

fn shade(c: [f64; 3]) -> Hsla {
    let [r, g, b] = c.map(|c| (c * 255.).round() as u32);
    gpui::rgb(r << 16 | g << 8 | b).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_written_becomes_a_picture() {
        let mut ink = Ink::default();
        assert!(ink.png().is_none());
        ink.lines.push(vec![(5., 5.)]);
        assert!(ink.area().is_none() && ink.png().is_none(), "a dot");
        // A quick line may be two points only.
        ink.lines[0].push((45., 5.));
        let png = image::load_from_memory(&ink.png().unwrap()).unwrap();
        assert!(png.width() > 160 && png.height() > 8);
        ink.lines.clear();
        ink.lines.push(
            (0..40)
                .map(|i| (50. + i as f32 * 2., 60. + (i % 7) as f32 * 3.))
                .collect(),
        );
        ink.lines.push(vec![(60., 100.)]);
        let png = image::load_from_memory(&ink.png().unwrap())
            .unwrap()
            .to_rgba8();
        assert!(png.width() > 300 && png.height() > 150);
        let ink = png.pixels().filter(|p| p.0[3] > 200).count();
        assert!(ink > 1000 && ink < png.pixels().len() / 2);
        assert_eq!(png.get_pixel(0, 0).0[3], 0);
    }
}

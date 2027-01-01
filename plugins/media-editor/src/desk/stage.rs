//! The picture in the window: where it is, and what is drawn of it there.

use gpui::{
    black, canvas, fill, outline, point, size, BorderStyle, BoxShadow, Corners, DispatchPhase,
    IntoElement, MouseMoveEvent, MouseUpEvent, RenderImage,
};
use image::{Frame, RgbaImage};

use super::*;
use crate::paint::Part;

/// What is left free beside the picture, and above and below it.
const FREE: (f32, f32) = (20., 12.);
/// Nobody looks at it in more than so many dots of the screen for one.
const NEAREST: f32 = 16.;

/// Where the picture is on the stage, in pixels of the window.
#[derive(Clone, Copy, Debug)]
pub(super) struct View {
    pub left: f32,
    pub top: f32,
    /// How many pixels one of its dots is.
    pub k: f32,
    /// All of it is seen, however large the window is.
    pub fits: bool,
}

impl Default for View {
    fn default() -> View {
        View {
            left: 0.,
            top: 0.,
            k: 1.,
            fits: true,
        }
    }
}

impl View {
    /// Larger or smaller, and what is at `at` stays there.
    pub fn zoom(&mut self, at: (f32, f32), by: f32) {
        let k = (self.k * by).clamp(0.001, NEAREST);
        let by = k / self.k;
        self.left = at.0 - (at.0 - self.left) * by;
        self.top = at.1 - (at.1 - self.top) * by;
        (self.k, self.fits) = (k, false);
    }

    /// Makes of it what there is room for. `dense` is how many dots of the screen a pixel is.
    fn settle(&mut self, picture: (u32, u32), room: (f32, f32), dense: f32) {
        let (w, h) = (picture.0 as f32, picture.1 as f32);
        let free = (
            (room.0 - 2. * FREE.0).max(1.),
            (room.1 - 2. * FREE.1).max(1.),
        );
        // No larger than it is: a dot is a dot of the screen.
        let whole = (free.0 / w).min(free.1 / h).min(1. / dense);
        if self.fits || self.k <= whole {
            (self.fits, self.k) = (true, whole);
        }
        self.k = self.k.min(NEAREST);
        let within = |at: f32, long: f32, room: f32, free: f32| match long * self.k {
            long if long + 2. * free <= room => (room - long) / 2.,
            long => at.clamp(room - free - long, free),
        };
        self.left = within(self.left, w, room.0, FREE.0);
        self.top = within(self.top, h, room.1, FREE.1);
    }
}

/// What was drawn last, which is only drawn again when something is another.
#[derive(Default)]
pub(super) struct Shown {
    /// The picture alone.
    base: Option<Base>,
    /// With the marks that lie still.
    still: Option<Still>,
    /// The one that does not.
    live: Option<(Arc<RenderImage>, [u32; 4])>,
}

struct Base {
    source: Arc<Source>,
    look: Look,
    part: Part,
    dots: Vec<u8>,
}

struct Still {
    marks: Vec<Arc<Mark>>,
    dark: bool,
    dots: Vec<u8>,
    image: Arc<RenderImage>,
}

fn image(dots: Vec<u8>, wide: u32, high: u32) -> Arc<RenderImage> {
    let dots = RgbaImage::from_raw(wide, high, dots).expect("as many as the size says");
    Arc::new(RenderImage::new([Frame::new(dots)]))
}

impl Shown {
    #[cfg(test)]
    pub fn dots(&self) -> &[u8] {
        &self.still.as_ref().expect("a picture that was drawn").dots
    }

    fn same_base(&self, source: &Arc<Source>, look: &Look, part: &Part) -> bool {
        self.base.as_ref().is_some_and(|b| {
            let same = b.look.crop == look.crop && b.look.turns == look.turns;
            same && b.look.size() == look.size()
                && b.part == *part
                && Arc::ptr_eq(&b.source, source)
        })
    }

    /// Draws `part` of a picture without one of its marks, and that one or a new one over it.
    fn draw(
        &mut self,
        source: &Arc<Source>,
        look: &Look,
        part: Part,
        without: Option<usize>,
        live: Option<&Mark>,
        window: &mut Window,
    ) {
        let mut drop_ = |image: Arc<RenderImage>| drop(window.drop_image(image));
        let marks = look.marks.iter().enumerate();
        let marks: Vec<Arc<Mark>> = marks
            .filter(|(n, _)| Some(*n) != without)
            .map(|(_, m)| m.clone())
            .collect();
        let dark = theme::dark();
        let same = self.same_base(source, look, &part);
        if !same {
            self.base = Some(Base {
                source: source.clone(),
                look: look.clone(),
                part,
                dots: paint::base(source, look, &part),
            });
        }
        let still = self.still.take().filter(|s| {
            let same = same && s.marks == marks && s.dark == dark;
            if !same {
                drop_(s.image.clone());
            }
            same
        });
        let still = still.unwrap_or_else(|| {
            let mut dots = self
                .base
                .as_ref()
                .map(|b| b.dots.clone())
                .unwrap_or_default();
            paint::marks(&mut dots, look, &part, marks.iter().map(|m| &**m));
            let mut shown = dots.clone();
            paint::for_screen(&mut shown, part.wide, source.clear, (0, 0), dark);
            Still {
                marks,
                dark,
                dots,
                image: image(shown, part.wide, part.high),
            }
        });
        if let Some((image, _)) = self.live.take() {
            drop_(image);
        }
        self.live = live.and_then(|mark| {
            let at = look.drawn(mark).through(part.of_picture(look)).grown(2.);
            let side = |n: f32, most: u32| n.clamp(0., most as f32) as u32;
            let (left, top) = (side(at.left, part.wide), side(at.top, part.high));
            let (right, bottom) = (
                side(at.right.ceil(), part.wide),
                side(at.bottom.ceil(), part.high),
            );
            if left >= right || top >= bottom {
                return None;
            }
            let some = Part {
                wide: right - left,
                high: bottom - top,
                left: part.left + left as f32,
                top: part.top + top as f32,
                ..part
            };
            let row = part.wide as usize * 4;
            let lines = still.dots.chunks_exact(row).skip(top as usize);
            let lines = lines.take(some.high as usize);
            let mut dots: Vec<u8> = lines
                .flat_map(|line| &line[left as usize * 4..right as usize * 4])
                .copied()
                .collect();
            paint::marks(&mut dots, look, &some, [mark]);
            let from = (left as usize, top as usize);
            paint::for_screen(&mut dots, some.wide, source.clear, from, dark);
            Some((
                image(dots, some.wide, some.high),
                [left, top, some.wide, some.high],
            ))
        });
        self.still = Some(still);
    }
}

impl Desk {
    pub(super) fn stage(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let me = cx.entity();
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                me.update(cx, |desk, cx| desk.paint_stage(bounds, window, cx));
                // Wherever it goes while something is held.
                let desk = me.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        desk.update(cx, |desk, cx| desk.moved(e, window, cx));
                    }
                });
                window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        me.update(cx, |desk, cx| desk.lifted(e, cx));
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }

    fn paint_stage(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let was = (self.stage, self.view.k, self.view.left, self.view.top);
        self.stage = bounds;
        let Some(work) = &self.work else {
            return;
        };
        let (source, look) = (work.source.clone(), &work.steps.now);
        let (dense, whole) = (window.scale_factor(), look.size());
        let room = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        self.view.settle(whole, room, dense);
        if was != (self.stage, self.view.k, self.view.left, self.view.top) && self.typing.is_some()
        {
            // The words that are typed were placed before this was known.
            let me = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = me.update(cx, |_, cx| cx.notify());
            });
        }

        // In dots of the screen, so that each of the picture's is one of those or a whole number of them.
        let view = self.view;
        let corner = pair(bounds.origin);
        let [left, top] = [corner.0 + view.left, corner.1 + view.top].map(|n| (n * dense).round());
        let long = |n: u32| (n as f32 * view.k * dense).round().max(1.);
        let (wide, high) = (long(whole.0), long(whole.1));
        let from = (
            left.max((corner.0 * dense).floor()),
            top.max((corner.1 * dense).floor()),
        );
        let to = (
            (left + wide).min(((corner.0 + room.0) * dense).ceil()),
            (top + high).min(((corner.1 + room.1) * dense).ceil()),
        );
        if to.0 <= from.0 || to.1 <= from.1 {
            return;
        }
        let zoom = (wide / whole.0 as f32, high / whole.1 as f32);
        let part = Part {
            wide: (to.0 - from.0) as u32,
            high: (to.1 - from.1) as u32,
            left: from.0 - left,
            top: from.1 - top,
            zoom,
            sharp: zoom.0 >= 2.,
        };
        let (without, live) = match (&self.hold, &self.typing) {
            (Some(Hold::Draw(mark)), _) => (None, Some(mark)),
            (
                Some(Hold::Move {
                    index,
                    now,
                    moved: true,
                    ..
                }),
                _,
            ) => (Some(*index), Some(now)),
            (_, Some(typing)) => (typing.index, None),
            _ => (None, None),
        };
        self.shown.draw(&source, look, part, without, live, window);

        let at = |x: f32, y: f32, w: f32, h: f32| {
            Bounds::new(
                point(px(x / dense), px(y / dense)),
                size(px(w / dense), px(h / dense)),
            )
        };
        let all = at(from.0, from.1, part.wide as f32, part.high as f32);
        let shadow = BoxShadow::new(px(0.), px(2.), black().opacity(0.2)).blur_radius(px(16.));
        window.paint_drop_shadows(all, Corners::default(), &[shadow]);
        let mut put = |at, image: &Arc<RenderImage>| {
            let _ = window.paint_image(at, at, Corners::default(), image.clone(), 0, false);
        };
        if let Some(still) = &self.shown.still {
            put(all, &still.image);
        }
        if let Some((image, [x, y, w, h])) = &self.shown.live {
            let (x, y) = (from.0 + *x as f32, from.1 + *y as f32);
            put(at(x, y, *w as f32, *h as f32), image);
        }

        // From dots of what comes of it to the window.
        let seen = |r: Rect| Rect {
            left: left / dense + r.left * zoom.0 / dense,
            top: top / dense + r.top * zoom.1 / dense,
            right: left / dense + r.right * zoom.0 / dense,
            bottom: top / dense + r.bottom * zoom.1 / dense,
        };
        let picked = match (&live, self.picked) {
            (Some(mark), Some(_)) => Some(*mark),
            (_, Some(n)) => look.marks.get(n).map(|m| &**m),
            _ => None,
        };
        if let Some(mark) = picked {
            let at = seen(mark.bounds().through(look.transform())).grown(5.);
            let mut line = outline(place(at), theme::accent(), BorderStyle::Dashed);
            line.corner_radii = Corners::all(px(4.));
            window.paint_quad(line);
        }
        if let Some(cut) = self.cut {
            paint_cut(seen(cut), all, window);
        }
    }
}

/// All but what is left is dark, and a line is around that, which is seen on white too.
fn paint_cut(cut: Rect, all: Bounds<Pixels>, window: &mut Window) {
    let (a, b) = (pair(all.origin), pair(all.bottom_right()));
    let whole = Rect::of(a, b);
    let dark = |r: Rect, window: &mut Window| {
        if r.wide() > 0. && r.tall() > 0. {
            window.paint_quad(fill(place(r), black().opacity(0.58)));
        }
    };
    let (top, bottom) = (
        cut.top.clamp(whole.top, whole.bottom),
        cut.bottom.clamp(whole.top, whole.bottom),
    );
    dark(
        Rect {
            bottom: top,
            ..whole
        },
        window,
    );
    dark(
        Rect {
            top: bottom,
            ..whole
        },
        window,
    );
    let beside = Rect {
        top,
        bottom,
        ..whole
    };
    let (left, right) = (
        cut.left.clamp(whole.left, whole.right),
        cut.right.clamp(whole.left, whole.right),
    );
    dark(
        Rect {
            right: left,
            ..beside
        },
        window,
    );
    dark(
        Rect {
            left: right,
            ..beside
        },
        window,
    );

    let white = gpui::white();
    let third = |n: f32| {
        let (x, y) = (
            cut.left + cut.wide() * n / 3.,
            cut.top + cut.tall() * n / 3.,
        );
        [
            Rect::of((x, cut.top), (x + 1., cut.bottom)),
            Rect::of((cut.left, y), (cut.right, y + 1.)),
        ]
    };
    for line in [1., 2.].into_iter().flat_map(third) {
        window.paint_quad(fill(place(line), white.opacity(0.45)));
    }
    let mut shade = outline(
        place(cut.grown(1.5)),
        black().opacity(0.45),
        BorderStyle::Solid,
    );
    shade.border_widths = px(4.).into();
    window.paint_quad(shade);
    let mut line = outline(place(cut.grown(0.5)), white, BorderStyle::Solid);
    line.border_widths = px(2.).into();
    window.paint_quad(line);
    // Something to take hold of in each corner.
    let (long, thick) = (18f32.min(cut.wide() / 2.).min(cut.tall() / 2.), 4.);
    for (x, right) in [(cut.left, false), (cut.right, true)] {
        for (y, bottom) in [(cut.top, false), (cut.bottom, true)] {
            let along = |at: f32, end: bool, long: f32| match end {
                false => (at - thick / 2., at + long),
                true => (at - long, at + thick / 2.),
            };
            let ((x0, x1), (y0, y1)) = (along(x, right, long), along(y, bottom, thick / 2.));
            window.paint_quad(fill(place(Rect::of((x0, y0), (x1, y1))), white));
            let ((x0, x1), (y0, y1)) = (along(x, right, thick / 2.), along(y, bottom, long));
            window.paint_quad(fill(place(Rect::of((x0, y0), (x1, y1))), white));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_seen_whole_and_no_larger_than_it_is() {
        let mut view = View::default();
        view.settle((2000, 1000), (1040., 824.), 1.);
        assert_eq!((view.k, view.left, view.top), (0.5, 20., 162.));
        view.settle((100, 50), (1040., 824.), 2.);
        assert_eq!((view.k, view.left), (0.5, 495.));
    }

    #[test]
    fn what_the_mouse_is_on_stays_there() {
        let mut view = View::default();
        view.settle((2000, 1000), (1040., 824.), 1.);
        let on = |v: &View| ((400. - v.left) / v.k, (300. - v.top) / v.k);
        let before = on(&view);
        view.zoom((400., 300.), 4.);
        view.settle((2000, 1000), (1040., 824.), 1.);
        let after = on(&view);
        assert!(!view.fits && view.k == 2.);
        assert!((before.0 - after.0).abs() < 0.01 && (before.1 - after.1).abs() < 0.01);
        // It cannot be lost beside the window, and out again it is whole.
        (view.left, view.top) = (9999., -9999.);
        view.settle((2000, 1000), (1040., 824.), 1.);
        assert_eq!((view.left, view.top), (20., 824. - 12. - 2000.));
        view.zoom((0., 0.), 0.01);
        view.settle((2000, 1000), (1040., 824.), 1.);
        assert!(view.fits && view.k == 0.5);
    }
}

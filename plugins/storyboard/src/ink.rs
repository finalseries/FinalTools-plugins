//! Strokes as pixels. The two layers of a picture are kept apart, since the eraser takes from one only.

use std::sync::Arc;

use gpui::RenderImage;
use image::{Frame, RgbaImage};
use tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, Paint, Path, PathBuilder, Pixmap, PixmapPaint,
    PremultipliedColorU8, Rect, Transform,
};

use crate::board::{Dot, Layer, Mark, Picture, Rub, Stroke, WIDE};
use crate::catch::Turn;

/// How far apart the points of a curve are, in pixels.
const FINE: f32 = 2.5;

/// A rectangle of pixels: left, top, right, bottom. The last two are outside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pixels {
    pub x: u32,
    pub y: u32,
    pub r: u32,
    pub b: u32,
}

impl Pixels {
    fn with(self, o: Pixels) -> Pixels {
        Pixels {
            x: self.x.min(o.x),
            y: self.y.min(o.y),
            r: self.r.max(o.r),
            b: self.b.max(o.b),
        }
    }

    pub fn meets(&self, o: &Pixels) -> bool {
        self.x < o.r && o.x < self.r && self.y < o.b && o.y < self.b
    }
}

/// The dots of a stroke as a smooth line. Between the first `from` dots it is there already. It ends half way before the
/// last dot, for the next one says where it bends, or at it when `end`.
pub fn curve(dots: &[Dot], from: usize, end: bool, fine: f32) -> Vec<Dot> {
    let half = |a: Dot, b: Dot| Dot {
        x: (a.x + b.x) / 2.,
        y: (a.y + b.y) / 2.,
        p: (a.p + b.p) / 2.,
    };
    let at = |n: usize| match n {
        0 => dots[0],
        n => half(dots[n], dots[n + 1]),
    };
    let mut all = Vec::new();
    let bends = dots.len().saturating_sub(1);
    for (n, &b) in dots.iter().enumerate().take(bends).skip(from.max(1)) {
        let (a, c) = (at(n - 1), at(n));
        if all.is_empty() {
            all.push(a);
        }
        let steps = ((b.far(a) + c.far(b)) / fine).ceil().clamp(1., 400.);
        for step in 1..=steps as usize {
            let t = step as f32 / steps;
            let (i, j, k) = ((1. - t) * (1. - t), 2. * t * (1. - t), t * t);
            all.push(Dot {
                x: a.x * i + b.x * j + c.x * k,
                y: a.y * i + b.y * j + c.y * k,
                p: a.p * i + b.p * j + c.p * k,
            });
        }
    }
    if end {
        if all.is_empty() && dots.len() > 1 {
            all.push(at(bends - 1));
        }
        all.extend(dots.last());
    }
    all
}

/// The two layers of a picture, of one size.
#[derive(Clone)]
pub struct Layers {
    draft: Pixmap,
    ink: Pixmap,
    /// How many pixels a unit has, and where the middle of the left edge of the picture is.
    k: f32,
    from: (f32, f32),
}

/// The size a picture of this width has, in pixels.
pub fn size(w: u32, ratio: f32) -> (u32, u32) {
    let w = w.max(1);
    (w, ((w as f32 / ratio).round() as u32).max(1))
}

impl Layers {
    pub fn new((w, h): (u32, u32)) -> Layers {
        let empty = || Pixmap::new(w.max(1), h.max(1)).expect("a size that is not zero");
        Layers {
            draft: empty(),
            ink: empty(),
            k: w as f32 / WIDE,
            from: (0., h as f32 / 2.),
        }
    }

    /// With all strokes of a picture.
    pub fn of(picture: &Picture, size: (u32, u32)) -> Layers {
        Layers::with(&picture.marks, size)
    }

    pub fn with(marks: &[Arc<Mark>], size: (u32, u32)) -> Layers {
        let mut layers = Layers::new(size);
        layers.draw_all(marks);
        layers
    }

    fn draw_all(&mut self, marks: &[Arc<Mark>]) {
        for mark in marks {
            if let Mark::Stroke(stroke) = &**mark {
                self.draw(stroke);
            }
        }
    }

    /// The same with what lies beside a picture of this size, as far as the picture is large. Says where in the picture the
    /// first pixel is.
    fn beyond(marks: &[Arc<Mark>], size: (u32, u32)) -> (Layers, (i32, i32)) {
        let picture = Layers::new(size);
        let bounds = marks.iter().filter_map(|mark| match &**mark {
            Mark::Stroke(s) => Some(picture.line(&s.dots, s.width, 0, true)?.bounds()),
            _ => None,
        });
        let none = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let (l, t, r, b) = bounds.fold(none, |a, b| {
            let (l, t) = (a.0.min(b.left()), a.1.min(b.top()));
            (l, t, a.2.max(b.right()), a.3.max(b.bottom()))
        });
        let (w, h) = (size.0 as f32, size.1 as f32);
        let (l, r) = ((l - 1.).clamp(-w, 2. * w), (r + 1.).clamp(-w, 2. * w));
        let (t, b) = ((t - 1.).clamp(-h, 2. * h), (b + 1.).clamp(-h, 2. * h));
        let (l, t) = (l.floor(), t.floor());
        let room = |from: f32, to: f32| (to.ceil() - from).max(1.) as u32;
        let mut layers = Layers::new((room(l, r), room(t, b)));
        layers.k = picture.k;
        layers.from = (picture.from.0 - l, picture.from.1 - t);
        layers.draw_all(marks);
        (layers, (l as i32, t as i32))
    }

    pub fn size(&self) -> (u32, u32) {
        (self.ink.width(), self.ink.height())
    }

    pub fn layer(&self, layer: Layer) -> &Pixmap {
        match layer {
            Layer::Draft => &self.draft,
            Layer::Ink => &self.ink,
        }
    }

    /// Whether nothing is seen of a layer. An eraser leaves a trace at its edges that nobody sees.
    pub fn empty(&self, layer: Layer) -> bool {
        self.layer(layer).pixels().iter().all(|p| p.alpha() < 8)
    }

    fn layer_mut(&mut self, layer: Layer) -> &mut Pixmap {
        match layer {
            Layer::Draft => &mut self.draft,
            Layer::Ink => &mut self.ink,
        }
    }

    /// Draws a stroke and says which pixels are others now.
    pub fn draw(&mut self, stroke: &Stroke) -> Option<Pixels> {
        if stroke.rubs.is_empty() {
            self.part(stroke, 0, true)
        } else {
            self.worn(stroke)
        }
    }

    /// The outline of a line of dots, in pixels.
    fn line(&self, dots: &[Dot], width: f32, from: usize, end: bool) -> Option<Path> {
        let (k, place) = (self.k, self.from);
        let line = curve(dots, from, end, FINE / k);
        let line: Vec<Dot> = line
            .into_iter()
            .map(|d| Dot {
                x: d.x * k + place.0,
                y: d.y * k + place.1,
                p: (width * k / 2. * (0.25 + 1.5 * d.p)).max(0.4),
            })
            .collect();
        outline(&line)
    }

    /// An area with these corners, or all of a rectangle that is not in it.
    fn area(&self, corners: &[Dot], but: Option<Rect>) -> Option<Path> {
        let mut path = PathBuilder::new();
        for (n, d) in corners.iter().enumerate() {
            let (x, y) = (d.x * self.k + self.from.0, d.y * self.k + self.from.1);
            match n {
                0 => path.move_to(x, y),
                _ => path.line_to(x, y),
            }
        }
        path.close();
        if let Some(but) = but {
            path.push_rect(but);
        }
        path.finish()
    }

    /// Which of the pixels something with these bounds is on.
    fn pixels(&self, bounds: Rect) -> Option<Pixels> {
        let (w, h) = self.size();
        let within = |v: f32, max: u32| v.clamp(0., max as f32) as u32;
        let all = Pixels {
            x: within(bounds.left().floor() - 1., w),
            y: within(bounds.top().floor() - 1., h),
            r: within(bounds.right().ceil() + 1., w),
            b: within(bounds.bottom().ceil() + 1., h),
        };
        (all.x < all.r && all.y < all.b).then_some(all)
    }

    /// A stroke from which something was taken before it was moved. It is made aside, for nothing else loses anything.
    fn worn(&mut self, stroke: &Stroke) -> Option<Pixels> {
        let path = self.line(&stroke.dots, stroke.width, 0, true)?;
        let at = self.pixels(path.bounds())?;
        let (x, y) = (at.x as f32, at.y as f32);
        let place = Transform::from_translate(-x, -y);
        let mut aside = Pixmap::new(at.r - at.x, at.b - at.y)?;
        let ink = paint(stroke.color);
        aside.fill_path(&path, &ink, FillRule::Winding, place, None);
        for rub in &stroke.rubs {
            match rub {
                Rub::Line(width, dots) => {
                    if let Some(path) = self.line(dots, *width, 0, true) {
                        let mut paint = ink.clone();
                        paint.blend_mode = BlendMode::DestinationOut;
                        aside.fill_path(&path, &paint, FillRule::Winding, place, None);
                    }
                }
                Rub::Inside(area) => {
                    if let Some(path) = self.area(area, None) {
                        take(&mut aside, &path, place);
                    }
                }
                Rub::Outside(area) => {
                    let all = Rect::from_ltrb(-1e5, -1e5, 1e5, 1e5);
                    if let Some(path) = self.area(area, all) {
                        take(&mut aside, &path, place);
                    }
                }
            }
        }
        let (x, y) = (at.x as i32, at.y as i32);
        let mut how = PixmapPaint::default();
        if stroke.erase {
            how.blend_mode = BlendMode::DestinationOut;
        }
        let to = self.layer_mut(stroke.layer);
        to.draw_pixmap(x, y, aside.as_ref(), &how, Transform::identity(), None);
        Some(at)
    }

    fn part(&mut self, stroke: &Stroke, from: usize, end: bool) -> Option<Pixels> {
        let path = self.line(&stroke.dots, stroke.width, from, end)?;
        let mut paint = paint(stroke.color);
        if stroke.erase {
            paint.blend_mode = BlendMode::DestinationOut;
        }
        self.layer_mut(stroke.layer).fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        self.pixels(path.bounds())
    }

    /// What is seen of the layers in a rectangle, as the screen wants it. None when that is nothing.
    pub fn tile(&self, at: Pixels, draft: bool, ink: bool) -> Option<Arc<RenderImage>> {
        let (w, h) = (at.r - at.x, at.b - at.y);
        let mut out = vec![0; w as usize * h as usize * 4];
        let mut any = false;
        for y in at.y..at.b {
            let row = |on: bool, from: &Pixmap| -> Vec<PremultipliedColorU8> {
                if !on {
                    return Vec::new();
                }
                let start = (y * from.width()) as usize;
                from.pixels()[start + at.x as usize..start + at.r as usize].to_vec()
            };
            let (under, over) = (row(draft, &self.draft), row(ink, &self.ink));
            let start = ((y - at.y) * w * 4) as usize;
            let out = &mut out[start..start + w as usize * 4];
            for (x, out) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let [r, g, b, a] = over_other(under.get(x), over.get(x));
                if a > 0 {
                    any = true;
                    let whole = |c: u8| (u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a);
                    *out = [whole(b) as u8, whole(g) as u8, whole(r) as u8, a];
                }
            }
        }
        any.then(|| picture(w, h, out))
    }
}

fn paint(color: u32) -> Paint<'static> {
    let [r, g, b] = rgb(color);
    let mut paint = Paint::default();
    paint.set_color_rgba8(r, g, b, 255);
    paint
}

/// Takes an area away.
fn take(from: &mut Pixmap, area: &Path, place: Transform) {
    let mut paint = paint(0);
    paint.blend_mode = BlendMode::DestinationOut;
    from.fill_path(area, &paint, FillRule::EvenOdd, place, None);
}

/// Some strokes that are held: they are moved, turned and scaled as pixels, on the rest of their picture.
pub struct Moving {
    rest: Layers,
    /// The two layers of what is held, no larger than they have to be, and where in the picture they are.
    held: [Pixmap; 2],
    from: (i32, i32),
    /// The picture as it is seen now.
    pub seen: Layers,
    at: Option<Pixels>,
}

impl Moving {
    pub fn new(rest: &[Arc<Mark>], held: &[Arc<Mark>], size: (u32, u32)) -> Moving {
        let rest = Layers::with(rest, size);
        // Also what is beside the picture, for it may come into it.
        let (all, beside) = Layers::beyond(held, size);
        let (w, h) = all.size();
        let mut at: Option<Pixels> = None;
        for layer in [Layer::Draft, Layer::Ink] {
            for (n, p) in all.layer(layer).pixels().iter().enumerate() {
                if p.alpha() > 0 {
                    let (x, y) = (n as u32 % w, n as u32 / w);
                    let one = Pixels {
                        x,
                        y,
                        r: x + 1,
                        b: y + 1,
                    };
                    at = Some(at.map_or(one, |at| at.with(one)));
                }
            }
        }
        let at = at.unwrap_or(Pixels {
            x: 0,
            y: 0,
            r: 1,
            b: 1,
        });
        debug_assert!(at.r <= w && at.b <= h);
        let part = |layer| {
            let mut part = Pixmap::new(at.r - at.x, at.b - at.y).expect("one pixel at least");
            let wide = (at.r - at.x) as usize;
            let from = all.layer(layer).pixels();
            for (n, row) in part.pixels_mut().chunks_exact_mut(wide).enumerate() {
                let start = (at.y as usize + n) * w as usize + at.x as usize;
                row.copy_from_slice(&from[start..start + wide]);
            }
            part
        };
        let mut moving = Moving {
            held: [part(Layer::Draft), part(Layer::Ink)],
            from: (beside.0 + at.x as i32, beside.1 + at.y as i32),
            seen: rest.clone(),
            rest,
            at: None,
        };
        moving.turn(Turn::NONE);
        moving
    }

    /// They are somewhere else now. Says which pixels are others.
    pub fn turn(&mut self, turn: Turn) -> Option<Pixels> {
        let old = self.at.take();
        let (w, h) = self.seen.size();
        if let Some(at) = old {
            for layer in [Layer::Draft, Layer::Ink] {
                let from = self.rest.layer(layer).pixels();
                let to = self.seen.layer_mut(layer).pixels_mut();
                for y in at.y..at.b {
                    let start = (y * w) as usize;
                    let row = start + at.x as usize..start + at.r as usize;
                    to[row.clone()].copy_from_slice(&from[row]);
                }
            }
        }
        let k = w as f32 / WIDE;
        let screen = Turn([k, 0., 0., k, 0., h as f32 / 2.]);
        let whole = screen.after(turn).after(screen.back());
        let whole = whole.after(Turn::by(self.from.0 as f32, self.from.1 as f32));
        let (x, y) = (self.held[0].width() as f32, self.held[0].height() as f32);
        let corners = [(0., 0.), (x, 0.), (x, y), (0., y)].map(|c| whole.at(c));
        let least = |of: fn(&(f32, f32)) -> f32| corners.iter().map(of).fold(f32::MAX, f32::min);
        let most = |of: fn(&(f32, f32)) -> f32| corners.iter().map(of).fold(f32::MIN, f32::max);
        let bounds = Rect::from_ltrb(least(|c| c.0), least(|c| c.1), most(|c| c.0), most(|c| c.1));
        self.at = bounds.and_then(|b| self.seen.pixels(b));
        if self.at.is_some() {
            let Turn([a, b, c, d, e, f]) = whole;
            let place = Transform::from_row(a, b, c, d, e, f);
            let how = PixmapPaint {
                quality: FilterQuality::Bilinear,
                ..Default::default()
            };
            for (layer, held) in [Layer::Draft, Layer::Ink].into_iter().zip(&self.held) {
                let to = self.seen.layer_mut(layer);
                to.draw_pixmap(0, 0, held.as_ref(), &how, place, None);
            }
        }
        match (old, self.at) {
            (Some(old), Some(new)) => Some(old.with(new)),
            (old, new) => old.or(new),
        }
    }
}

fn over_other(
    under: Option<&PremultipliedColorU8>,
    over: Option<&PremultipliedColorU8>,
) -> [u8; 4] {
    let all = |c: &PremultipliedColorU8| [c.red(), c.green(), c.blue(), c.alpha()];
    match (under.map(all), over.map(all)) {
        (None, None) => [0; 4],
        (Some(one), None) | (None, Some(one)) => one,
        (Some(under), Some(over)) => {
            let left = 255 - u32::from(over[3]);
            let mix = |n: usize| over[n] + ((u32::from(under[n]) * left + 127) / 255) as u8;
            [mix(0), mix(1), mix(2), mix(3)]
        }
    }
}

/// Pixels that are blue, green, red and how much there is of them, not multiplied.
pub fn picture(w: u32, h: u32, pixels: Vec<u8>) -> Arc<RenderImage> {
    let pixels = RgbaImage::from_raw(w, h, pixels).expect("as many as the size says");
    Arc::new(RenderImage::new([Frame::new(pixels)]))
}

pub fn rgb(color: u32) -> [u8; 3] {
    let [_, r, g, b] = color.to_be_bytes();
    [r, g, b]
}

pub fn color(rgb_: u32, alpha: f32) -> Color {
    let [r, g, b] = rgb(rgb_);
    Color::from_rgba8(r, g, b, (alpha * 255.).round() as u8)
}

/// The outline of a line whose dots say how far it reaches to each side: a circle at each and a band between two. All go
/// around the same way, so nothing is a hole where they lie on each other.
fn outline(line: &[Dot]) -> Option<Path> {
    let mut path = PathBuilder::new();
    for dot in line {
        let r = dot.p;
        path.push_oval(Rect::from_xywh(dot.x - r, dot.y - r, r * 2., r * 2.)?);
    }
    for two in line.windows(2) {
        let (a, b) = (two[0], two[1]);
        let far = b.far(a);
        if far > 0.01 {
            let (x, y) = ((b.y - a.y) / far, (a.x - b.x) / far);
            path.move_to(a.x + x * a.p, a.y + y * a.p);
            path.line_to(b.x + x * b.p, b.y + y * b.p);
            path.line_to(b.x - x * b.p, b.y - y * b.p);
            path.line_to(a.x - x * a.p, a.y - y * a.p);
            path.close();
        }
    }
    path.finish()
}

/// A stroke while it is drawn. It grows piece by piece, and is drawn once more as a whole at its end, for the edges of the
/// pieces lie on each other.
pub struct Growing {
    before: Pixmap,
    drawn: usize,
    touched: Option<Pixels>,
}

impl Growing {
    pub fn new(layers: &Layers, layer: Layer) -> Growing {
        Growing {
            before: layers.layer(layer).clone(),
            drawn: 0,
            touched: None,
        }
    }

    /// Draws the dots that are new, or all of them when it `starts` again. Says which pixels are others now.
    pub fn grow(&mut self, layers: &mut Layers, stroke: &Stroke, starts: bool) -> Option<Pixels> {
        if starts || stroke.dots.len() < 3 {
            return self.end(layers, stroke);
        }
        let new = layers.part(stroke, self.drawn + 1, false);
        self.drawn = stroke.dots.len() - 2;
        self.touch(new);
        new
    }

    /// Draws all of it.
    pub fn end(&mut self, layers: &mut Layers, stroke: &Stroke) -> Option<Pixels> {
        let old = self.back(layers, stroke.layer);
        self.drawn = 0;
        self.touched = layers.draw(stroke);
        match (old, self.touched) {
            (Some(old), Some(new)) => Some(old.with(new)),
            (old, new) => old.or(new),
        }
    }

    /// As if it had not been.
    pub fn back(&mut self, layers: &mut Layers, layer: Layer) -> Option<Pixels> {
        let at = self.touched.take()?;
        let to = layers.layer_mut(layer);
        let wide = to.width() as usize;
        for y in at.y as usize..at.b as usize {
            let row = y * wide + at.x as usize..y * wide + at.r as usize;
            to.pixels_mut()[row.clone()].copy_from_slice(&self.before.pixels()[row]);
        }
        Some(at)
    }

    fn touch(&mut self, new: Option<Pixels>) {
        self.touched = match (self.touched, new) {
            (Some(old), Some(new)) => Some(old.with(new)),
            (old, new) => old.or(new),
        };
    }
}

/// How large the pieces are that go to the screen by themselves.
const TILE: u32 = 256;

/// The rectangles a picture of this size is shown in.
pub fn tiles((w, h): (u32, u32)) -> impl Iterator<Item = Pixels> {
    let steps = move |max: u32| (0..max).step_by(TILE as usize);
    steps(h).flat_map(move |y| {
        steps(w).map(move |x| Pixels {
            x,
            y,
            r: (x + TILE).min(w),
            b: (y + TILE).min(h),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (u32, u32) = (800, 450);

    fn stroke(dots: Vec<Dot>) -> Stroke {
        Stroke {
            layer: Layer::Ink,
            erase: false,
            color: 0x123456,
            width: 12.,
            dots,
            rubs: Vec::new(),
        }
    }

    /// A line that goes over itself many times, up and down and around.
    fn curl() -> Stroke {
        stroke(
            (0..400)
                .map(|n| {
                    let t = n as f32 * 0.11;
                    Dot {
                        x: 500. + t.sin() * (60. + n as f32 * 0.8),
                        y: (t * 1.3).cos() * 200.,
                        p: 0.5 + 0.4 * (t * 0.7).sin(),
                    }
                })
                .collect(),
        )
    }

    fn at(layers: &Layers, x: f32, y: f32) -> u8 {
        let (w, h) = layers.size();
        let k = w as f32 / WIDE;
        let (x, y) = ((x * k) as u32, (y * k + h as f32 / 2.) as u32);
        layers.ink.pixel(x, y).unwrap().alpha()
    }

    #[test]
    fn a_stroke_has_no_holes_where_it_crosses_itself() {
        let mut layers = Layers::new(SIZE);
        let curl = curl();
        layers.draw(&curl);
        for dot in curve(&curl.dots, 0, true, 1.) {
            assert_eq!(at(&layers, dot.x, dot.y), 255, "{dot:?}");
        }
    }

    #[test]
    fn a_stroke_drawn_piece_by_piece_is_the_whole_one_at_its_end() {
        let curl = curl();
        let mut whole = Layers::new(SIZE);
        whole.draw(&curl);
        let mut layers = Layers::new(SIZE);
        let mut growing = Growing::new(&layers, Layer::Ink);
        for n in 1..=curl.dots.len() {
            let part = stroke(curl.dots[..n].to_vec());
            growing.grow(&mut layers, &part, false);
        }
        // Only the edges are others, and what comes after the last bend.
        let last = *curl.dots.last().unwrap();
        for dot in curve(&curl.dots, 0, true, 1.) {
            if dot.far(last) > 40. {
                assert_eq!(at(&layers, dot.x, dot.y), 255, "{dot:?}");
            }
        }
        growing.end(&mut layers, &curl);
        assert!(layers.ink == whole.ink);
        growing.back(&mut layers, Layer::Ink);
        assert!(layers.ink == Layers::new(SIZE).ink);
    }

    #[test]
    fn the_eraser_takes_from_its_layer_only() {
        let across = |layer, erase| Stroke {
            layer,
            erase,
            // Of the same width, a trace of the edges would be left.
            width: if erase { 60. } else { 40. },
            ..stroke(vec![
                Dot {
                    x: 100.,
                    y: 0.,
                    p: 0.5,
                },
                Dot {
                    x: 900.,
                    y: 0.,
                    p: 0.5,
                },
            ])
        };
        let mut layers = Layers::new(SIZE);
        layers.draw(&across(Layer::Draft, false));
        layers.draw(&across(Layer::Ink, false));
        layers.draw(&across(Layer::Ink, true));
        assert_eq!(at(&layers, 500., 0.), 0);
        assert_eq!(layers.draft.pixel(400, 225).unwrap().alpha(), 255);
        let all = Pixels {
            x: 0,
            y: 0,
            r: SIZE.0,
            b: SIZE.1,
        };
        assert!(layers.tile(all, true, true).is_some());
        assert!(layers.tile(all, false, true).is_none());
        assert!(layers.tile(all, true, false).is_some());
    }

    #[test]
    fn what_is_taken_from_a_stroke_is_taken_from_no_other() {
        let line = |y, rubs| Stroke {
            width: 40.,
            rubs,
            ..stroke(vec![Dot { x: 100., y, p: 0.5 }, Dot { x: 900., y, p: 0.5 }])
        };
        let dot = |x, y| Dot { x, y, p: 0.5 };
        let area = |x: f32| {
            let corners = [(x, -50.), (x + 100., -50.), (x + 100., 50.), (x, 50.)];
            corners.map(|(x, y)| dot(x, y)).to_vec()
        };
        let mut layers = Layers::new(SIZE);
        layers.draw(&line(20., Vec::new()));
        let rubs = [
            Rub::Line(60., vec![dot(500., -50.), dot(500., 50.)]),
            Rub::Inside(area(200.).into()),
        ];
        layers.draw(&line(-20., rubs.to_vec()));
        for (x, there) in [(500., 0), (250., 0), (400., 255), (700., 255)] {
            assert_eq!(at(&layers, x, -24.), there, "{x}");
            assert_eq!(at(&layers, x, 24.), 255, "{x}");
        }
        let mut layers = Layers::new(SIZE);
        layers.draw(&line(0., vec![Rub::Outside(area(200.).into())]));
        assert_eq!([250., 150., 350.].map(|x| at(&layers, x, 0.)), [255, 0, 0]);
        // And one with a hole in it.
        let cut = [Arc::new(Mark::Stroke(line(
            0.,
            vec![Rub::Inside(area(200.).into())],
        )))];
        let layers = Layers::with(&cut, SIZE);
        assert_eq!(
            [250., 150., 350.].map(|x| at(&layers, x, 0.)),
            [0, 255, 255]
        );
    }

    #[test]
    fn what_is_held_is_seen_where_it_will_be() {
        let marks = |y: f32| {
            let line = |y| Dot { x: 300., y, p: 0.5 };
            [Arc::new(Mark::Stroke(stroke(vec![line(y), line(y + 80.)])))]
        };
        let (rest, held) = (marks(-150.), marks(0.));
        let mut moving = Moving::new(&rest, &held, SIZE);
        let both = [rest[0].clone(), held[0].clone()];
        assert!(moving.seen.ink == Layers::with(&both, SIZE).ink);
        assert!(moving.turn(Turn::by(200., 20.)).is_some());
        let seen = |x, y| at(&moving.seen, x, y);
        assert_eq!(
            [seen(300., -110.), seen(300., 40.), seen(500., 60.)],
            [255, 0, 255]
        );
        moving.turn(Turn::turned(std::f32::consts::FRAC_PI_2).about((300., 40.)));
        let seen = |x, y| at(&moving.seen, x, y);
        assert_eq!(
            [seen(300., 10.), seen(270., 40.), seen(500., 60.)],
            [0, 255, 0]
        );
    }

    #[test]
    fn what_is_held_comes_into_the_picture_whole() {
        // Its middle is on the edge, so that half of it is outside.
        let line = |x| {
            let dot = |y| Dot { x, y, p: 0.5 };
            let line = Stroke {
                width: 60.,
                ..stroke(vec![dot(-100.), dot(100.)])
            };
            [Arc::new(Mark::Stroke(line))]
        };
        let mut moving = Moving::new(&[], &line(0.), SIZE);
        moving.turn(Turn::by(100., 0.));
        let there = Layers::with(&line(100.), SIZE);
        for x in [60., 76., 90., 110., 124., 140.] {
            assert_eq!(at(&moving.seen, x, 0.), at(&there, x, 0.), "{x}");
        }
        // Even one of which nothing is seen.
        let mut moving = Moving::new(&[], &line(-200.), SIZE);
        moving.turn(Turn::by(300., 0.));
        assert_eq!(at(&moving.seen, 80., 0.), 255);
    }

    #[test]
    fn an_eraser_with_a_hole_takes_away_beside_it() {
        let dot = |x, y| Dot { x, y, p: 0.5 };
        let line = |erase, rubs| Stroke {
            width: 40.,
            erase,
            rubs,
            ..stroke(vec![dot(100., 0.), dot(900., 0.)])
        };
        let mut layers = Layers::new(SIZE);
        layers.draw(&line(false, Vec::new()));
        let hole = Rub::Line(60., vec![dot(500., -50.), dot(500., 50.)]);
        layers.draw(&line(true, vec![hole]));
        assert_eq!([300., 500.].map(|x| at(&layers, x, 0.)), [0, 255]);
    }

    #[test]
    fn harder_is_wider_and_a_single_dot_is_seen() {
        let wide = |p| {
            let mut layers = Layers::new(SIZE);
            layers.draw(&stroke(vec![Dot { x: 500., y: 0., p }]));
            layers.ink.pixels().iter().filter(|p| p.alpha() > 0).count()
        };
        assert!(wide(0.) > 0);
        assert!(wide(0.) < wide(0.5) && wide(0.5) < wide(1.));
    }

    #[test]
    fn a_tile_has_the_colour_and_covers_its_part() {
        let mut layers = Layers::new(SIZE);
        layers.draw(&stroke(vec![Dot {
            x: 500.,
            y: 0.,
            p: 1.,
        }]));
        let all: Vec<_> = tiles(SIZE).collect();
        let area: u32 = all.iter().map(|t| (t.r - t.x) * (t.b - t.y)).sum();
        assert_eq!(area, SIZE.0 * SIZE.1);
        let seen: Vec<_> = all
            .iter()
            .filter_map(|t| layers.tile(*t, true, true).map(|i| (*t, i)))
            .collect();
        assert_eq!(seen.len(), 1);
        let (at, tile) = &seen[0];
        let start = (((225 - at.y) * (at.r - at.x) + 400 - at.x) * 4) as usize;
        let bytes = tile.as_bytes(0).unwrap();
        assert_eq!(bytes[start..start + 4], [0x56, 0x34, 0x12, 255]);
    }
}

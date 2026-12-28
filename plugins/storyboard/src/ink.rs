//! Strokes as pixels. The two layers of a picture are kept apart, since the eraser takes from one only.

use std::sync::Arc;

use gpui::RenderImage;
use image::{Frame, RgbaImage};
use tiny_skia::{
    BlendMode, Color, FillRule, Paint, Path, PathBuilder, Pixmap, PremultipliedColorU8, Rect,
    Transform,
};

use crate::board::{Dot, Layer, Mark, Picture, Stroke, WIDE};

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
        }
    }

    /// With all strokes of a picture.
    pub fn of(picture: &Picture, size: (u32, u32)) -> Layers {
        let mut layers = Layers::new(size);
        for mark in &picture.marks {
            if let Mark::Stroke(stroke) = &**mark {
                layers.draw(stroke);
            }
        }
        layers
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
        self.part(stroke, 0, true)
    }

    fn part(&mut self, stroke: &Stroke, from: usize, end: bool) -> Option<Pixels> {
        let (w, h) = self.size();
        let k = w as f32 / WIDE;
        let line = curve(&stroke.dots, from, end, FINE / k);
        let line: Vec<Dot> = line
            .into_iter()
            .map(|d| Dot {
                x: d.x * k,
                y: d.y * k + h as f32 / 2.,
                p: (stroke.width * k / 2. * (0.25 + 1.5 * d.p)).max(0.4),
            })
            .collect();
        let path = outline(&line)?;
        let bounds = path.bounds();
        let [r, g, b] = rgb(stroke.color);
        let mut paint = Paint::default();
        paint.set_color_rgba8(r, g, b, 255);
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
        let within = |v: f32, max: u32| v.clamp(0., max as f32) as u32;
        let all = Pixels {
            x: within(bounds.left().floor() - 1., w),
            y: within(bounds.top().floor() - 1., h),
            r: within(bounds.right().ceil() + 1., w),
            b: within(bounds.bottom().ceil() + 1., h),
        };
        (all.x < all.r && all.y < all.b).then_some(all)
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

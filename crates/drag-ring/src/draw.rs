//! How it looks.

use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint,
    Point, PremultipliedColorU8, RadialGradient, SpreadMode, Stroke, Transform,
};

use crate::shape::{self, EDGE, GAP, INNER, MIDDLE, OUTER};
use crate::text::{self, Mask};
use crate::Say;

/// The corners of a part.
const ROUND: f32 = 7.0;
/// How much of it all covers what is behind.
const COVERS: f32 = 0.96;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colours {
    back: [u8; 3],
    text: [u8; 3],
    quiet: [u8; 3],
    line: [u8; 3],
    chosen: [u8; 3],
    done: [u8; 3],
}

impl Colours {
    pub fn of(dark: bool) -> Colours {
        if dark {
            return Colours {
                back: [44, 44, 46],
                text: [245, 245, 247],
                quiet: [160, 160, 166],
                line: [72, 72, 76],
                chosen: [255, 92, 53],
                done: [48, 209, 88],
            };
        }
        Colours {
            back: [255, 255, 255],
            text: [29, 29, 31],
            quiet: [120, 120, 126],
            line: [226, 226, 231],
            chosen: [255, 92, 53],
            done: [52, 199, 89],
        }
    }
}

fn paint([r, g, b]: [u8; 3]) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(r, g, b, 255);
    paint
}

/// Dots of its side.
pub fn side(scale: f32) -> u32 {
    (2.0 * (OUTER + EDGE) * scale).ceil() as u32
}

/// The ring with what is in each part, one of which may be chosen, and what is in the middle.
pub fn ring(
    labels: &[&str],
    chosen: Option<usize>,
    middle: &str,
    colours: Colours,
    scale: f32,
) -> Option<Pixmap> {
    let side = side(scale);
    let mut all = Pixmap::new(side, side)?;
    let half = side as f32 / 2.0;
    let to = Transform::from_scale(scale, scale).post_translate(half, half);
    shadow(&mut all, to);
    let mut top = Pixmap::new(side, side)?;
    for n in 0..labels.len() {
        let is_chosen = chosen == Some(n);
        let colour = if is_chosen {
            colours.chosen
        } else {
            colours.back
        };
        part(&mut top, n, labels.len(), &paint(colour), to);
    }
    let disc = PathBuilder::from_circle(0.0, 0.0, MIDDLE)?;
    top.fill_path(&disc, &paint(colours.back), FillRule::Winding, to, None);
    let covers = PixmapPaint {
        opacity: COVERS,
        ..PixmapPaint::default()
    };
    all.draw_pixmap(0, 0, top.as_ref(), &covers, Transform::identity(), None);
    for (n, label) in labels.iter().enumerate() {
        let (from, until) = shape::angles(n, labels.len());
        let angle = (from + until) / 2.0;
        let far = (INNER + OUTER) / 2.0 * scale;
        let at = (half + far * angle.sin(), half - far * angle.cos());
        let is_chosen = chosen == Some(n);
        let colour = if is_chosen { [255; 3] } else { colours.text };
        put(&mut all, &text::mask(label, 14.0 * scale, true), at, colour);
    }
    let small = text::mask(middle, 12.0 * scale, false);
    put(&mut all, &small, (half, half), colours.quiet);
    Some(all)
}

fn shadow(to: &mut Pixmap, how: Transform) {
    let far = OUTER + EDGE - 5.0;
    let black = |a: u8| Color::from_rgba8(0, 0, 0, a);
    let stops = vec![
        GradientStop::new(0.0, black(46)),
        GradientStop::new((OUTER - 6.0) / far, black(46)),
        GradientStop::new((OUTER + 4.0) / far, black(18)),
        GradientStop::new(1.0, black(0)),
    ];
    let middle = Point::from_xy(0.0, 0.0);
    let shades = RadialGradient::new(
        middle,
        0.0,
        middle,
        far,
        stops,
        SpreadMode::Pad,
        Transform::identity(),
    );
    let (Some(shader), Some(disc)) = (shades, PathBuilder::from_circle(0.0, 0.0, far)) else {
        return;
    };
    let paint = Paint {
        shader,
        ..Paint::default()
    };
    let how = how.pre_translate(0.0, 4.0);
    to.fill_path(&disc, &paint, FillRule::Winding, how, None);
}

fn part(to: &mut Pixmap, n: usize, count: usize, paint: &Paint, how: Transform) {
    let mut path = PathBuilder::new();
    if count == 1 {
        path.push_circle(0.0, 0.0, OUTER);
        path.push_circle(0.0, 0.0, INNER);
        if let Some(path) = path.finish() {
            to.fill_path(&path, paint, FillRule::EvenOdd, how, None);
        }
        return;
    }
    let (from, until) = shape::angles(n, count);
    // What is drawn is smaller all around, and a round line as wide as that makes the corners.
    let (inner, outer) = (INNER + ROUND, OUTER - ROUND);
    let side = GAP / 2.0 + ROUND;
    let mut line = |far: f32, back: bool| {
        // The gap is as wide inside as outside.
        let off = (side / far).asin();
        let (from, until) = (from + off, until - off);
        const STEPS: usize = 48;
        for step in 0..=STEPS {
            let step = if back { STEPS - step } else { step };
            let angle = from + (until - from) * step as f32 / STEPS as f32;
            let (x, y) = (far * angle.sin(), -far * angle.cos());
            if path.is_empty() {
                path.move_to(x, y);
            } else {
                path.line_to(x, y);
            }
        }
    };
    line(outer, false);
    line(inner, true);
    path.close();
    let Some(path) = path.finish() else {
        return;
    };
    to.fill_path(&path, paint, FillRule::Winding, how, None);
    let line = Stroke {
        width: 2.0 * ROUND,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    to.stroke_path(&path, paint, &line, how, None);
}

/// What became of it, on one line.
pub fn pill(say: &Say, colours: Colours, scale: f32) -> Option<Pixmap> {
    const HIGH: f32 = 44.0;
    const SIGN: f32 = 11.0;
    let (Say::Going(_, words) | Say::Done(words) | Say::Failed(words)) = say;
    let words = text::mask(words, 13.5 * scale, false);
    let wide = words.width as f32 / scale + 62.0;
    let (w, h) = (wide + 2.0 * EDGE, HIGH + 2.0 * EDGE);
    let mut all = Pixmap::new((w * scale).ceil() as u32, (h * scale).ceil() as u32)?;
    let to = Transform::from_scale(scale, scale);
    // Many that are hardly seen, one on the other, are soft.
    for n in 0..12 {
        let more = n as f32;
        let mut black = Paint::default();
        black.set_color_rgba8(0, 0, 0, 5);
        let at = (EDGE - more, EDGE - more + 4.0);
        let shape = round(
            at,
            (wide + 2.0 * more, HIGH + 2.0 * more),
            HIGH / 2.0 + more,
        )?;
        all.fill_path(&shape, &black, FillRule::Winding, to, None);
    }
    let shape = round((EDGE, EDGE), (wide, HIGH), HIGH / 2.0)?;
    all.fill_path(&shape, &paint(colours.back), FillRule::Winding, to, None);
    let sign = to.pre_translate(EDGE + 25.0, EDGE + HIGH / 2.0);
    let line = |width: f32| Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    let white = paint([255; 3]);
    match say {
        Say::Going(part, _) => {
            let ring = PathBuilder::from_circle(0.0, 0.0, SIGN - 1.5)?;
            all.stroke_path(&ring, &paint(colours.line), &line(3.0), sign, None);
            let end = part.clamp(0.02, 1.0) * std::f32::consts::TAU;
            let mut arc = PathBuilder::new();
            for step in 0..=60 {
                let angle = end * step as f32 / 60.0;
                let far = SIGN - 1.5;
                let (x, y) = (far * angle.sin(), -far * angle.cos());
                if step == 0 {
                    arc.move_to(x, y);
                } else {
                    arc.line_to(x, y);
                }
            }
            all.stroke_path(
                &arc.finish()?,
                &paint(colours.chosen),
                &line(3.0),
                sign,
                None,
            );
        }
        Say::Done(_) | Say::Failed(_) => {
            let is_done = matches!(say, Say::Done(_));
            let colour = if is_done {
                colours.done
            } else {
                colours.chosen
            };
            let disc = PathBuilder::from_circle(0.0, 0.0, SIGN)?;
            all.fill_path(&disc, &paint(colour), FillRule::Winding, sign, None);
            let mut mark = PathBuilder::new();
            if is_done {
                mark.move_to(-4.6, 0.4);
                mark.line_to(-1.4, 3.6);
                mark.line_to(4.8, -3.4);
            } else {
                mark.move_to(0.0, -5.0);
                mark.line_to(0.0, 1.0);
                mark.move_to(0.0, 4.8);
                mark.line_to(0.0, 4.9);
            }
            all.stroke_path(&mark.finish()?, &white, &line(2.2), sign, None);
        }
    }
    let x = (EDGE + 44.0) * scale + words.width as f32 / 2.0;
    put(
        &mut all,
        &words,
        (x, (EDGE + HIGH / 2.0) * scale),
        colours.text,
    );
    Some(all)
}

fn round((x, y): (f32, f32), (w, h): (f32, f32), r: f32) -> Option<tiny_skia::Path> {
    // So far from the corner a curve is a quarter of a circle.
    let c = r * 0.447_7;
    let mut path = PathBuilder::new();
    path.move_to(x + r, y);
    path.line_to(x + w - r, y);
    path.cubic_to(x + w - c, y, x + w, y + c, x + w, y + r);
    path.line_to(x + w, y + h - r);
    path.cubic_to(x + w, y + h - c, x + w - c, y + h, x + w - r, y + h);
    path.line_to(x + r, y + h);
    path.cubic_to(x + c, y + h, x, y + h - c, x, y + h - r);
    path.line_to(x, y + r);
    path.cubic_to(x, y + c, x + c, y, x + r, y);
    path.close();
    path.finish()
}

/// Words with their middle there.
fn put(to: &mut Pixmap, mask: &Mask, at: (f32, f32), [r, g, b]: [u8; 3]) {
    let left = (at.0 - mask.width as f32 / 2.0).round() as i32;
    let top = (at.1 - mask.height as f32 / 2.0).round() as i32;
    let (width, height) = (to.width() as i32, to.height() as i32);
    let dots = to.pixels_mut();
    for y in 0..mask.height as i32 {
        for x in 0..mask.width as i32 {
            let (px, py) = (left + x, top + y);
            if px < 0 || py < 0 || px >= width || py >= height {
                continue;
            }
            let a = u32::from(mask.dots[(y * mask.width as i32 + x) as usize]);
            let dot = &mut dots[(py * width + px) as usize];
            let over = |new: u8, old: u8| {
                ((u32::from(new) * a + u32::from(old) * (255 - a) + 127) / 255) as u8
            };
            let alpha = over(255, dot.alpha());
            let new = PremultipliedColorU8::from_rgba(
                over(r, dot.red()).min(alpha),
                over(g, dot.green()).min(alpha),
                over(b, dot.blue()).min(alpha),
                alpha,
            );
            *dot = new.unwrap_or(*dot);
        }
    }
}

//! What a loop around some lines means: which of them are in it, and what comes of them when they are somewhere else, larger
//! or turned. What was rubbed out of a line stays rubbed out wherever the line goes.

use std::sync::Arc;

use crate::board::{Dot, Layer, Light, Mark, Note, Picture, Rub, Stroke};
use crate::export::Show;
use crate::ink::curve;
use crate::marks::gap;
use crate::sheet::Area;

/// How something is moved, turned and scaled: a place becomes (a·x + c·y + e, b·x + d·y + f).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn(pub [f32; 6]);

impl Turn {
    pub const NONE: Turn = Turn([1., 0., 0., 1., 0., 0.]);

    pub fn by(x: f32, y: f32) -> Turn {
        Turn([1., 0., 0., 1., x, y])
    }

    pub fn scaled(x: f32, y: f32) -> Turn {
        Turn([x, 0., 0., y, 0., 0.])
    }

    pub fn turned(angle: f32) -> Turn {
        let (sin, cos) = angle.sin_cos();
        Turn([cos, sin, -sin, cos, 0., 0.])
    }

    /// The other one first, and then this.
    pub fn after(self, first: Turn) -> Turn {
        let (Turn(a), Turn(b)) = (self, first);
        Turn([
            a[0] * b[0] + a[2] * b[1],
            a[1] * b[0] + a[3] * b[1],
            a[0] * b[2] + a[2] * b[3],
            a[1] * b[2] + a[3] * b[3],
            a[0] * b[4] + a[2] * b[5] + a[4],
            a[1] * b[4] + a[3] * b[5] + a[5],
        ])
    }

    /// The same around another place than the corner.
    pub fn about(self, (x, y): (f32, f32)) -> Turn {
        Turn::by(x, y).after(self).after(Turn::by(-x, -y))
    }

    /// The way back.
    pub fn back(self) -> Turn {
        let Turn([a, b, c, d, e, f]) = self;
        let whole = a * d - b * c;
        let whole = if whole.abs() < 1e-9 { 1e-9 } else { whole };
        Turn([
            d / whole,
            -b / whole,
            -c / whole,
            a / whole,
            (c * f - d * e) / whole,
            (b * e - a * f) / whole,
        ])
    }

    pub fn at(self, (x, y): (f32, f32)) -> (f32, f32) {
        let Turn(m) = self;
        (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
    }

    /// How much larger things are.
    pub fn grows(self) -> f32 {
        let Turn(m) = self;
        (m[0] * m[3] - m[1] * m[2]).abs().sqrt()
    }

    fn dot(self, dot: Dot) -> Dot {
        let (x, y) = self.at((dot.x, dot.y));
        Dot { x, y, ..dot }
    }

    fn dots(self, dots: &[Dot]) -> Vec<Dot> {
        dots.iter().map(|d| self.dot(*d)).collect()
    }
}

/// A mark somewhere else, turned and scaled. A frame is what the camera sees, so it goes along and grows, but it stays level
/// and keeps its shape; and words are read from left to right.
pub fn bent(mark: &Mark, turn: Turn) -> Mark {
    let k = turn.grows();
    match mark {
        Mark::Stroke(s) => Mark::Stroke(Stroke {
            width: s.width * k,
            dots: turn.dots(&s.dots),
            rubs: s
                .rubs
                .iter()
                .map(|rub| match rub {
                    Rub::Line(width, dots) => Rub::Line(width * k, turn.dots(dots)),
                    Rub::Inside(dots) => Rub::Inside(turn.dots(dots).into()),
                    Rub::Outside(dots) => Rub::Outside(turn.dots(dots).into()),
                })
                .collect(),
            ..s.clone()
        }),
        Mark::Camera(a, b) => Mark::Camera(turn.dot(*a), turn.dot(*b)),
        Mark::Subject(dots) => Mark::Subject(turn.dots(dots)),
        Mark::Frame(a, b) => {
            let (x, y) = turn.at(((a.x + b.x) / 2., (a.y + b.y) / 2.));
            let (w, h) = ((b.x - a.x) / 2. * k, (b.y - a.y) / 2. * k);
            let corner = |sign: f32, of: &Dot| Dot {
                x: x + w * sign,
                y: y + h * sign,
                ..*of
            };
            Mark::Frame(corner(-1., a), corner(1., b))
        }
        Mark::Light(light) => Mark::Light(Light {
            sun: turn.dot(light.sun),
            to: turn.dot(light.to),
            ..*light
        }),
        Mark::Words(note) => Mark::Words(Note {
            at: turn.dot(note.at),
            size: note.size * k,
            ..note.clone()
        }),
    }
}

/// A mark that can be caught, with what is still seen of it.
#[derive(Clone, Debug)]
pub struct Thing {
    /// Which mark of the picture it is.
    pub n: usize,
    /// Its layer, or none for what is said about the picture.
    pub layer: Option<Layer>,
    /// Places on it, and how far it reaches to the sides there.
    pub seen: Vec<(f32, f32, f32)>,
    /// What came near to it later and took some of it.
    rubs: Vec<Rub>,
}

/// How far apart the places on a line are.
const STEP: f32 = 6.;

/// Whether a ray to the right crosses this edge. Keep the direction even for descending edges.
fn crosses(from: &Dot, to: &Dot, (x, y): (f32, f32)) -> bool {
    if (to.y > y) != (from.y > y) {
        let across = (from.x - to.x) * (y - to.y) / (from.y - to.y) + to.x;
        return x < across;
    }
    false
}

/// Whether a place is in an area with these corners.
pub fn within(area: &[Dot], at: (f32, f32)) -> bool {
    let mut inside = false;
    let Some(mut from) = area.last() else {
        return false;
    };
    for to in area {
        inside ^= crosses(from, to, at);
        from = to;
    }
    inside
}

/// How far a line reaches to the sides.
fn half(width: f32, p: f32) -> f32 {
    width / 2. * (0.25 + 1.5 * p)
}

const SEGMENTS: usize = 8;
// At most 192 KiB of bounds live at once, shared by all erasers in things.
const MAX_BLOCKS: usize = 8192;

/// Bounds on the starts of consecutive segments and how far any one can go on either axis.
struct Block {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    step: f32,
    wide: f32,
}

impl Block {
    fn new(width: f32, dots: &[Dot]) -> Self {
        let (mut left, mut top) = (dots[0].x, dots[0].y);
        let (mut right, mut bottom) = (left, top);
        let (mut step, mut pressure) = (0_f32, dots[0].p);
        for pair in dots.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            left = left.min(a.x);
            top = top.min(a.y);
            right = right.max(a.x);
            bottom = bottom.max(a.y);
            step = step.max((b.x - a.x).abs()).max((b.y - a.y).abs());
            // At t in [0, 1] pressure is greatest at 0 or 1. The rounded end can differ from b.p.
            pressure = pressure.max(a.p).max(a.p + (b.p - a.p));
        }
        Self {
            left,
            top,
            right,
            bottom,
            step,
            wide: half(width, pressure),
        }
    }

    fn far(&self, (x, y, reach): (f32, f32, f32)) -> bool {
        // Keep the two subtractions in projection order. Even after rounding, x - right
        // bounds x - a.x below, and step bounds (b.x - a.x) * t above. Likewise for -x and ±y.
        let r = self.wide + reach;
        x - self.right - self.step > r
            || self.left - x - self.step > r
            || y - self.bottom - self.step > r
            || self.top - y - self.step > r
    }
}

struct Bent {
    rub: Rub,
    blocks: Box<[Block]>,
}

fn segments(dots: &[Dot], i: usize) -> &[Dot] {
    let start = i * SEGMENTS;
    &dots[start..(start + SEGMENTS + 1).min(dots.len())]
}

/// What takes something away as it is seen: the line of an eraser is bent as it is drawn.
fn bends(rub: &Rub, remaining: &mut usize) -> Bent {
    let rub = match rub {
        Rub::Line(width, dots) => Rub::Line(*width, curve(dots, 0, true, STEP)),
        area => area.clone(),
    };
    let mut blocks = Box::default();
    if let Rub::Line(width, dots) = &rub {
        let count = dots.len().saturating_sub(1).div_ceil(SEGMENTS);
        if count > 2
            && count <= *remaining
            && *width >= 0.
            && width.is_finite()
            && dots
                .iter()
                .all(|d| d.x.is_finite() && d.y.is_finite() && d.p.is_finite())
        {
            blocks = (0..count)
                .map(|i| Block::new(*width, segments(dots, i)))
                .collect();
            *remaining -= count;
        }
    }
    Bent { rub, blocks }
}

/// Whether something so large at a place loses some of itself.
fn near(bent: &Bent, (x, y, reach): (f32, f32, f32)) -> bool {
    let at = Dot { x, y, p: 0. };
    let edge = |area: &[Dot]| {
        let ends = area.iter().zip(area.iter().cycle().skip(1));
        ends.into_iter().any(|(a, b)| gap(at, *a, *b) < reach)
    };
    match &bent.rub {
        Rub::Line(width, dots) => {
            let hits = |two: &[Dot]| {
                let (a, b) = (two[0], two[1]);
                let (along, long) = ((b.x - a.x, b.y - a.y), b.far(a));
                let t = (x - a.x) * along.0 + (y - a.y) * along.1;
                let t = (t / (long * long).max(1e-6)).clamp(0., 1.);
                let wide = half(*width, a.p + (b.p - a.p) * t);
                (x - a.x - along.0 * t).hypot(y - a.y - along.1 * t) < wide + reach
            };
            if dots.len() == 1 {
                return hits(&[dots[0], dots[0]]);
            }
            if bent.blocks.is_empty() {
                return dots.windows(2).any(hits);
            }
            bent.blocks.iter().enumerate().any(|(i, block)| {
                !block.far((x, y, reach)) && segments(dots, i).windows(2).any(hits)
            })
        }
        Rub::Inside(area) => within(area, (x, y)) || edge(area),
        Rub::Outside(area) => !within(area, (x, y)) || edge(area),
    }
}

/// Whether nothing is left of a line at a place. What is left of its edges alone is still seen.
fn gone(rubs: &[&Bent], (x, y, reach): (f32, f32, f32)) -> bool {
    let round = (0..8).map(|n| {
        let (sin, cos) = (n as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
        (x + cos * reach * 0.85, y + sin * reach * 0.85, 0.)
    });
    let mut all = std::iter::once((x, y, 0.)).chain(round);
    !rubs.is_empty() && all.all(|at| rubs.iter().any(|rub| near(rub, at)))
}

/// The area around what an eraser takes, to see at once that it is far away.
fn around(rub: &Rub) -> Option<(f32, f32, f32, f32)> {
    let (dots, more) = match rub {
        Rub::Line(width, dots) => (&dots[..], *width),
        Rub::Inside(dots) => (&dots[..], 0.),
        Rub::Outside(_) => return None,
    };
    let first = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let all = dots.iter().fold(first, |a, d| {
        (a.0.min(d.x), a.1.min(d.y), a.2.max(d.x), a.3.max(d.y))
    });
    Some((all.0 - more, all.1 - more, all.2 + more, all.3 + more))
}

/// Places along a mark, evenly spaced.
fn along(mark: &Mark, wide: &impl Fn(&Note) -> f32) -> Vec<(f32, f32, f32)> {
    let line = |dots: &[Dot], reach: &dyn Fn(usize) -> f32| {
        let mut all = vec![(dots[0].x, dots[0].y, reach(0))];
        for (n, two) in dots.windows(2).enumerate() {
            let (a, b) = (two[0], two[1]);
            let steps = (b.far(a) / STEP).ceil().clamp(1., 2000.);
            for step in 1..=steps as usize {
                let t = step as f32 / steps;
                let (x, y) = (a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
                all.push((x, y, reach(n + 1)));
            }
        }
        all
    };
    match mark {
        Mark::Stroke(s) => {
            let dots = curve(&s.dots, 0, true, STEP);
            line(&dots, &|n| half(s.width, dots[n].p))
        }
        Mark::Camera(a, b) => line(&[*a, *b], &|_| 3.),
        Mark::Subject(dots) => line(dots, &|_| 3.),
        Mark::Frame(a, b) => {
            let (right, left) = (Dot { y: a.y, ..*b }, Dot { y: b.y, ..*a });
            line(&[*a, right, *b, left, *a], &|_| 3.)
        }
        Mark::Light(l) => line(&[l.sun, l.to], &|n| if n == 0 { 30. } else { 15. }),
        Mark::Words(note) => {
            let wide = wide(note);
            let parts = [0., 0.25, 0.5, 0.75, 1.];
            let place = |part| (note.at.x + part * wide, note.at.y, note.size / 2.);
            parts.map(place).into()
        }
    }
}

/// All that can be caught in a picture as it is seen now, the lowest first.
pub fn things(picture: &Picture, show: Show, wide: impl Fn(&Note) -> f32) -> Vec<Thing> {
    let seen = |mark: &Mark| match mark.layer() {
        Some(Layer::Draft) => show.draft,
        Some(Layer::Ink) => show.ink,
        None => show.marks,
    };
    // What takes something away, and where it is.
    let mut remaining = MAX_BLOCKS;
    let takes = picture.marks.iter().enumerate().filter_map(|(n, mark)| {
        let (layer, rub) = match &**mark {
            Mark::Stroke(s) if s.erase => (s.layer, Rub::Line(s.width, s.dots.clone())),
            _ => return None,
        };
        let at = around(&rub);
        Some((n, layer, bends(&rub, &mut remaining), at, rub))
    });
    let takes: Vec<_> = takes.collect();
    let mut all = Vec::new();
    for (n, mark) in picture.marks.iter().enumerate() {
        if mark.takes() || !seen(mark) {
            continue;
        }
        let layer = mark.layer();
        let later = takes.iter().filter(|t| t.0 > n && Some(t.1) == layer);
        let later: Vec<_> = later.collect();
        let mut takes = vec![false; later.len()];
        // Bounds for a mark's own rubs are freed before the next mark.
        let mut available = remaining;
        let own: Vec<_> = match &**mark {
            Mark::Stroke(s) => s
                .rubs
                .iter()
                .map(|rub| bends(rub, &mut available))
                .collect(),
            _ => Vec::new(),
        };
        let mut left = along(mark, &wide);
        left.retain(|&(x, y, reach)| {
            let at = (x, y, reach);
            let mut rubs: Vec<_> = own.iter().filter(|rub| near(rub, at)).collect();
            for (rub, takes) in later.iter().zip(&mut takes) {
                let far = rub.3.is_some_and(|(l, t, r, b)| {
                    x + reach < l || x - reach > r || y + reach < t || y - reach > b
                });
                if !far && near(&rub.2, at) {
                    rubs.push(&rub.2);
                    *takes = true;
                }
            }
            !gone(&rubs, at)
        });
        if left.is_empty() {
            continue;
        }
        let rubs = later.iter().zip(takes).filter(|(_, takes)| *takes);
        all.push(Thing {
            n,
            layer,
            seen: left,
            rubs: rubs.map(|(rub, _)| rub.4.clone()).collect(),
        });
    }
    all
}

/// The area that some of them are in. It is never so small that nobody can hold it.
pub fn area(things: &[Thing]) -> Area {
    let places = things.iter().flat_map(|t| &t.seen);
    let first = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let (l, t, r, b) = places.fold(first, |a, (x, y, w)| {
        (
            a.0.min(x - w),
            a.1.min(y - w),
            a.2.max(x + w),
            a.3.max(y + w),
        )
    });
    let side = |from: f32, to: f32| match to - from {
        far if far < 12. => (from - 6., far + 12.),
        far => (from, far),
    };
    let ((x, w), (y, h)) = (side(l, r), side(t, b));
    Area { x, y, w, h }
}

/// The layers in the order in which they are asked: what the pen in use has drawn comes first.
pub fn order(pen: Layer) -> [Option<Layer>; 3] {
    match pen {
        Layer::Draft => [Some(Layer::Draft), Some(Layer::Ink), None],
        Layer::Ink => [Some(Layer::Ink), Some(Layer::Draft), None],
    }
}

/// What a loop has caught.
pub enum Catch {
    Nothing,
    /// These, and the rest is on other layers.
    Things(Vec<Thing>, Vec<Thing>),
    /// Only bits of long lines are in it. These are cut out.
    Bits(Vec<Thing>),
}

/// For many queries on the same loop, keep only the edges that can cross each row.
fn by_height<'a>(
    round: &'a [Dot],
    top: f32,
    bottom: f32,
    all: &[Thing],
) -> Option<impl Fn((f32, f32)) -> bool + 'a> {
    const ROWS: usize = 64;
    if !(20..=4096).contains(&round.len())
        || all.iter().map(|thing| thing.seen.len()).sum::<usize>() < 128
    {
        return None;
    }
    let scale = ROWS as f32 / (bottom - top);
    if !scale.is_finite() || scale <= 0. || round.iter().any(|d| !d.y.is_finite()) {
        return None;
    }
    let row = move |y: f32| (((y - top) * scale) as usize).min(ROWS - 1);
    let mut rows: [Vec<_>; ROWS] = std::array::from_fn(|_| Vec::new());
    // A loop that doubles back too often would fill most rows. Limit the total to 8 edges
    // per corner on average and fall back to the full scan if it would cost more.
    let mut remaining = 8 * round.len();
    let mut from = round.last()?;
    for to in round {
        // row is monotone. Including both ends also covers queries rounded onto a boundary.
        let (a, b) = (row(from.y), row(to.y));
        remaining = remaining.checked_sub(a.abs_diff(b) + 1)?;
        for edges in &mut rows[a.min(b)..=a.max(b)] {
            edges.push((from, to));
        }
        from = to;
    }
    Some(move |at: (f32, f32)| {
        let y = at.1;
        if y < top || y >= bottom {
            return false;
        }
        let mut inside = false;
        for &(from, to) in &rows[row(y)] {
            inside ^= crosses(from, to, at);
        }
        inside
    })
}

/// A line of which most lies in the loop comes whole.
pub fn gather(all: Vec<Thing>, round: &[Dot], pen: Layer) -> Catch {
    let (mut l, mut t, mut r, mut b) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for d in round {
        (l, t, r, b) = (l.min(d.x), t.min(d.y), r.max(d.x), b.max(d.y));
    }
    let indexed = by_height(round, t, b, &all);
    let contains = |at| {
        indexed
            .as_ref()
            .map_or_else(|| within(round, at), |test| test(at))
    };
    let meant = |thing: &Thing| {
        let inside = thing
            .seen
            .iter()
            .filter(|(x, y, _)| contains((*x, *y)))
            .count();
        if inside * 2 >= thing.seen.len() {
            return true;
        }
        // Or the loop is a bit small but plainly meant for it: around its middle, and not much smaller.
        let a = area(std::slice::from_ref(thing));
        let middle = (a.x + a.w / 2., a.y + a.h / 2.);
        inside > 0 && a.w < (r - l) * 2. && a.h < (b - t) * 2. && contains(middle)
    };
    let (whole, bits): (Vec<_>, Vec<_>) = all.into_iter().partition(meant);
    for layer in order(pen) {
        if whole.iter().any(|t| t.layer == layer) {
            let (mine, rest) = whole.into_iter().partition(|t| t.layer == layer);
            return Catch::Things(mine, rest);
        }
    }
    for layer in order(pen).into_iter().flatten() {
        let mine = bits.iter().filter(|t| t.layer == Some(layer));
        let mine = mine.filter_map(|thing| {
            let mut thing = thing.clone();
            thing.seen.retain(|(x, y, _)| contains((*x, *y)));
            (!thing.seen.is_empty()).then_some(thing)
        });
        let mine: Vec<_> = mine.collect();
        if !mine.is_empty() {
            return Catch::Bits(mine);
        }
    }
    Catch::Nothing
}

/// The one that is meant by a tap that may be off by so much.
pub fn tapped(
    all: &[Thing],
    picture: &Picture,
    at: Dot,
    off: f32,
    pen: Layer,
    wide: impl Fn(&Note) -> f32,
) -> Option<Thing> {
    let mut best: Option<(f32, &Thing)> = None;
    for thing in all {
        let far = thing.seen.iter().map(|(x, y, w)| {
            let to = Dot {
                x: *x,
                y: *y,
                p: 0.,
            };
            at.far(to) - w
        });
        let mut far = far.fold(f32::MAX, f32::min);
        if thing.layer.is_none()
            && crate::marks::meant(&picture.marks[thing.n], at, off * 0.6, &wide)
        {
            far = far.min(0.);
        }
        if far > off {
            continue;
        }
        let place = order(pen).iter().position(|l| *l == thing.layer);
        let far = far + place.unwrap_or(0) as f32 * off * 0.35;
        // Of two the upper one.
        if best.is_none_or(|b| far <= b.0) {
            best = Some((far, thing));
        }
    }
    best.map(|b| b.1.clone())
}

/// The marks of a picture without what is caught, and what is caught, with all that was taken from it. With a loop only what
/// is in it is caught, and the rest of these lines stays.
pub fn part(
    picture: &Picture,
    caught: &[Thing],
    round: Option<&[Dot]>,
) -> (Vec<Arc<Mark>>, Vec<Arc<Mark>>) {
    let mut rest = picture.clone();
    match round {
        // Others may reach into the loop, and lose nothing.
        Some(round) => {
            let round: Arc<[Dot]> = round.into();
            for thing in caught {
                let mark = rest.marks.get_mut(thing.n).map(Arc::make_mut);
                if let Some(Mark::Stroke(stroke)) = mark {
                    stroke.rubs.push(Rub::Inside(round.clone()));
                }
            }
        }
        None => {
            let mut n = 0;
            rest.marks.retain(|_| {
                n += 1;
                !caught.iter().any(|t| t.n == n - 1)
            });
            rest.tidy();
        }
    }
    (rest.marks, loose(picture, caught, round))
}

/// What is caught by itself, with all that was taken from it.
pub fn loose(picture: &Picture, caught: &[Thing], round: Option<&[Dot]>) -> Vec<Arc<Mark>> {
    let round = round.map(|round| Rub::Outside(round.into()));
    let loose = caught.iter().filter_map(|thing| {
        let mark = picture.marks.get(thing.n)?;
        let Mark::Stroke(stroke) = &**mark else {
            return Some(mark.clone());
        };
        if thing.rubs.is_empty() && round.is_none() {
            return Some(mark.clone());
        }
        let mut stroke = stroke.clone();
        stroke.rubs.extend(thing.rubs.iter().cloned());
        stroke.rubs.extend(round.clone());
        Some(Arc::new(Mark::Stroke(stroke)))
    });
    loose.collect()
}

/// What is caught is somewhere else now, and its marks are the last ones of a picture that has so many.
pub fn settled(caught: &[Thing], turn: Turn, count: usize) -> Vec<Thing> {
    let first = count - caught.len();
    let k = turn.grows();
    let settled = caught.iter().enumerate().map(|(n, thing)| Thing {
        n: first + n,
        layer: thing.layer,
        seen: thing
            .seen
            .iter()
            .map(|(x, y, w)| {
                let (x, y) = turn.at((*x, *y));
                (x, y, w * k)
            })
            .collect(),
        rubs: Vec::new(),
    });
    settled.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dot(x: f32, y: f32) -> Dot {
        Dot { x, y, p: 0.5 }
    }

    fn stroke(layer: Layer, erase: bool, width: f32, line: &[(f32, f32)]) -> Arc<Mark> {
        Arc::new(Mark::Stroke(Stroke {
            layer,
            erase,
            color: 0,
            width,
            dots: line.iter().map(|(x, y)| dot(*x, *y)).collect(),
            rubs: Vec::new(),
        }))
    }

    fn all(marks: &[Arc<Mark>]) -> (Picture, Vec<Thing>) {
        let picture = Picture {
            marks: marks.to_vec(),
            ..Default::default()
        };
        let things = things(&picture, Show::default(), |_| 40.);
        (picture, things)
    }

    fn round(x: f32, y: f32, w: f32, h: f32) -> Vec<Dot> {
        [(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
            .map(|(x, y)| dot(x, y))
            .into()
    }

    #[test]
    fn eraser_blocks_share_ends_and_leave_tangencies_to_the_exact_test() {
        let line = Rub::Line(8., (0..20).map(|i| dot(i as f32 * 4., 0.)).collect());
        let mut remaining = 3;
        let bent = bends(&line, &mut remaining);
        assert_eq!((bent.blocks.len(), remaining), (3, 0));
        let plain = bends(&line, &mut remaining);
        assert!(plain.blocks.is_empty());
        let Rub::Line(_, dots) = &bent.rub else {
            unreachable!()
        };
        for x in [0., dots[SEGMENTS].x, dots[2 * SEGMENTS].x, 75., 76.] {
            for y in [6_f32.next_down(), 6., 6_f32.next_up()] {
                for at in [(x, y, 2.), (x, -y, 2.)] {
                    assert_eq!(near(&bent, at), y < 6.);
                    assert_eq!(near(&bent, at), near(&plain, at));
                }
            }
        }
        let mut remaining = MAX_BLOCKS;
        for n in [1, 2, 2 * SEGMENTS + 1] {
            let short = Rub::Line(8., vec![dot(0., 0.); n]);
            let bent = bends(&short, &mut remaining);
            assert!(bent.blocks.is_empty());
            assert!(near(&bent, (0., 0., 0.)));
        }
        assert_eq!(remaining, MAX_BLOCKS);
    }

    #[test]
    fn projection_can_round_to_a_hit_beyond_the_last_dot() {
        // On the final segment, x - a.x and b.x - a.x both round to -2^24.
        // A box expanded around the raw endpoints would discard this hit.
        let mut dots = vec![dot(33554432., 0.); 3];
        dots.push(dot(0.25, 0.));
        let line = Rub::Line(0.125, dots);
        let mut remaining = MAX_BLOCKS;
        let bent = bends(&line, &mut remaining);
        assert!(!bent.blocks.is_empty());
        let at = (-0.25, 0., 0.);
        assert!(near(&bends(&line, &mut 0), at));
        assert!(near(&bent, at));
    }

    #[test]
    fn skipping_distant_segments_agrees_with_testing_every_pair() {
        let mut seed = 7_u32;
        let mut random = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / 16777216.
        };
        for i in 0..64 {
            let width = [0.01, 1., 14., 80.][i % 4];
            let mut dots = Vec::new();
            for j in 0..(18 + i % 17) {
                let mut d = dot(random() * 90. - 45., random() * 90. - 45.);
                d.p = [0., 1., random()][j % 3];
                dots.push(d);
                if j % 5 == 0 {
                    dots.push(d);
                }
            }
            let line = Rub::Line(width, dots);
            let mut remaining = MAX_BLOCKS;
            let bent = bends(&line, &mut remaining);
            assert!(!bent.blocks.is_empty());
            let plain = bends(&line, &mut 0);
            for _ in 0..128 {
                let at = (random() * 120. - 60., random() * 120. - 60., random() * 6.);
                assert_eq!(near(&bent, at), near(&plain, at), "case {i} at {at:?}");
            }
        }
    }

    #[test]
    fn a_long_eraser_only_follows_earlier_ink_on_its_layer() {
        let line = [(0., 0.), (200., 0.)];
        let ink = stroke(Layer::Ink, false, 3., &line);
        let path: Vec<_> = (-20..=20).map(|i| (100., i as f32 * 5.)).collect();
        let (picture, things) = all(&[
            ink.clone(),
            stroke(Layer::Draft, false, 3., &line),
            stroke(Layer::Ink, true, 16., &path),
            ink,
        ]);
        assert_eq!(things.len(), 3);
        assert_eq!(things[0].rubs.len(), 1);
        assert!(things[1].rubs.is_empty() && things[2].rubs.is_empty());
        assert!(things[0].seen.len() < things[1].seen.len());
        assert_eq!(things[1].seen, things[2].seen);
        let mine = loose(&picture, &things[..1], None);
        let moved = bent(&mine[0], Turn::by(0., 200.));
        let (_, there) = all(&[Arc::new(moved)]);
        assert_eq!(there[0].seen.len(), things[0].seen.len());
    }

    #[test]
    fn a_turn_and_its_way_back_are_nothing() {
        let turn = Turn::turned(0.7).about((100., 30.));
        let turn = Turn::scaled(2., 0.5).about((40., 40.)).after(turn);
        let back = turn.back().after(turn);
        for at in [(0., 0.), (500., -200.), (33., 7.)] {
            let (x, y) = back.at(at);
            assert!((x - at.0).hypot(y - at.1) < 0.01);
        }
        assert!((turn.grows() - 1.).abs() < 0.001);
        assert_eq!(Turn::by(3., 4.).at((1., 1.)), (4., 5.));
    }

    #[test]
    fn a_frame_stays_level_and_keeps_its_shape() {
        let frame = Mark::Frame(dot(100., 0.), dot(300., 100.));
        let turn = Turn::turned(1.).about((0., 0.));
        let Mark::Frame(a, b) = bent(&frame, turn.after(Turn::scaled(2., 2.))) else {
            panic!("another mark");
        };
        assert!((b.x - a.x - 400.).abs() < 0.1 && (b.y - a.y - 200.).abs() < 0.1);
    }

    #[test]
    fn a_loop_takes_what_is_mostly_in_it_and_the_pens_own_first() {
        let marks = [
            stroke(Layer::Draft, false, 6., &[(100., 0.), (200., 0.)]),
            stroke(Layer::Ink, false, 6., &[(100., 40.), (200., 40.)]),
            stroke(Layer::Ink, false, 6., &[(150., 60.), (900., 60.)]),
        ];
        let (_, things) = all(&marks);
        let area = round(80., -20., 160., 120.);
        let caught = gather(things.clone(), &area, Layer::Ink);
        let Catch::Things(mine, rest) = caught else {
            panic!("no things");
        };
        assert_eq!((mine.len(), mine[0].n), (1, 1));
        assert_eq!((rest.len(), rest[0].n), (1, 0));
        let Catch::Things(mine, _) = gather(things.clone(), &area, Layer::Draft) else {
            panic!("no things");
        };
        assert_eq!(mine[0].n, 0);
        // Only a bit of the long one.
        let area = round(500., 30., 100., 60.);
        let Catch::Bits(bits) = gather(things.clone(), &area, Layer::Draft) else {
            panic!("no bits");
        };
        assert_eq!((bits.len(), bits[0].n), (1, 2));
        assert!(bits[0].seen.iter().all(|s| s.0 >= 500. && s.0 <= 600.));
        let area = round(500., 200., 100., 60.);
        assert!(matches!(gather(things, &area, Layer::Ink), Catch::Nothing));
    }

    #[test]
    fn rows_agree_with_the_full_loop_at_edges_and_vertices() {
        let mut corners = vec![dot(-32., 0.)];
        corners.extend((0..=64).map(|i| dot(i as f32, i as f32)));
        corners.push(dot(-32., 64.));
        let line = Thing {
            n: 1,
            layer: Some(Layer::Ink),
            seen: (-128..128).map(|x| (x as f32, 32., 1.)).collect(),
            rubs: vec![],
        };
        let mut reversed = corners.clone();
        reversed.reverse();
        for corners in [corners, reversed] {
            let indexed = by_height(&corners, 0., 64., std::slice::from_ref(&line)).unwrap();
            for d in &corners {
                for y in [d.y.next_down(), d.y, d.y.next_up()] {
                    for x in [d.x.next_down(), d.x, d.x.next_up()] {
                        assert_eq!(indexed((x, y)), within(&corners, (x, y)), "{x}, {y}");
                    }
                }
            }
            let Catch::Bits(bits) = gather(vec![line.clone()], &corners, Layer::Ink) else {
                panic!("expected the part inside the loop");
            };
            assert_eq!(bits[0].seen, line.seen[96..160]);
        }
    }

    #[test]
    fn small_selections_and_repeated_vertical_folds_skip_the_index() {
        let mut corners: Vec<_> = (0..64).map(|i| dot(i as f32, (i % 2) as f32)).collect();
        let lines = [Thing {
            n: 0,
            layer: Some(Layer::Ink),
            seen: vec![(0., 0., 1.); 128],
            rubs: vec![],
        }];
        assert!(by_height(&corners, 0., 1., &lines).is_none());
        corners.sort_by(|a, b| a.y.total_cmp(&b.y));
        assert!(by_height(&corners, 0., 1., &lines).is_some());
        assert!(by_height(&corners, 0., 1., &[]).is_none());
        assert!(by_height(&corners[..4], 0., 1., &lines).is_none());
        corners[1].y = f32::NAN;
        assert!(by_height(&corners, 0., 1., &lines).is_none());
    }

    #[test]
    fn what_was_rubbed_out_goes_along_and_is_not_caught() {
        let marks = [
            stroke(Layer::Ink, false, 6., &[(100., 0.), (500., 0.)]),
            stroke(Layer::Ink, true, 40., &[(300., -50.), (300., 50.)]),
            stroke(Layer::Ink, false, 6., &[(100., 100.), (500., 100.)]),
        ];
        let (picture, things) = all(&marks);
        assert_eq!(things.len(), 2);
        assert!(things[0].seen.iter().all(|s| (s.0 - 300.).abs() > 15.));
        assert!(!things[0].rubs.is_empty() && things[1].rubs.is_empty());
        let (rest, mine) = part(&picture, &things[..1], None);
        // The eraser has nothing before it any more, so it is gone, too.
        assert_eq!(rest, marks[2..]);
        let Mark::Stroke(moved) = &*mine[0] else {
            panic!("another mark");
        };
        assert_eq!(moved.rubs.len(), 1);
        let moved = bent(&mine[0], Turn::by(0., 200.));
        let (_, there) = all(&[Arc::new(moved)]);
        assert!(there[0].seen.iter().all(|s| (s.0 - 300.).abs() > 15.));
        assert_eq!(there[0].seen.len(), things[0].seen.len());
    }

    #[test]
    fn a_bit_that_is_cut_out_leaves_the_rest() {
        let marks = [stroke(Layer::Ink, false, 6., &[(100., 0.), (900., 0.)])];
        let (picture, things) = all(&marks);
        let area = round(400., -50., 100., 100.);
        let Catch::Bits(bits) = gather(things, &area, Layer::Ink) else {
            panic!("no bits");
        };
        let (mut rest, mine) = part(&picture, &bits, Some(&area));
        assert_eq!((rest.len(), mine.len()), (1, 1));
        rest.extend(mine.iter().map(|m| Arc::new(bent(m, Turn::by(0., 100.)))));
        let (_, now) = all(&rest);
        assert_eq!(now.len(), 2);
        let inside = |s: &(f32, f32, f32), off: f32| s.0 > 400. - off && s.0 < 500. + off;
        assert!(!now[0].seen.iter().any(|s| inside(s, -3.)));
        assert!(now[1].seen.iter().all(|s| inside(s, 3.) && s.1 == 100.));
        let settled = settled(&bits, Turn::by(0., 100.), rest.len());
        assert_eq!(settled[0].n, 1);
        assert!(settled[0].seen.len().abs_diff(now[1].seen.len()) <= 2);
    }

    #[test]
    fn a_line_whose_edge_is_in_the_loop_loses_nothing() {
        let marks = [
            stroke(Layer::Ink, false, 6., &[(100., 0.), (900., 0.)]),
            stroke(Layer::Ink, false, 80., &[(100., 60.), (900., 60.)]),
        ];
        let (picture, things) = all(&marks);
        let area = round(400., -30., 100., 60.);
        let Catch::Bits(bits) = gather(things, &area, Layer::Ink) else {
            panic!("no bits");
        };
        assert_eq!((bits.len(), bits[0].n), (1, 0));
        let (rest, _) = part(&picture, &bits, Some(&area));
        assert!(rest[0] != marks[0] && rest[1] == marks[1]);
    }

    #[test]
    fn what_is_left_beside_a_thin_eraser_is_caught() {
        let line = [(100., 0.), (500., 0.)];
        let thick = stroke(Layer::Ink, false, 60., &line);
        let thin = stroke(Layer::Ink, true, 20., &[(50., 0.), (550., 0.)]);
        let (_, things) = all(&[thick.clone(), thin]);
        assert_eq!((things.len(), things[0].rubs.len()), (1, 1));
        // Three of them side by side leave nothing.
        let row = |y| stroke(Layer::Ink, true, 24., &[(50., y), (550., y)]);
        assert!(all(&[thick, row(-20.), row(0.), row(20.)]).1.is_empty());
    }

    #[test]
    fn a_line_is_caught_where_it_is_drawn_and_not_where_its_dots_are() {
        // It turns sharply at the second dot, and the drawn line cuts that corner.
        let bend = [(100., 0.), (300., 200.), (500., 0.)];
        let marks = [
            stroke(Layer::Ink, false, 6., &bend),
            stroke(Layer::Ink, true, 20., &[(322., 133.)]),
        ];
        let (_, things) = all(&marks);
        assert_eq!(things[0].rubs.len(), 1);
        assert!(things[0].seen.iter().all(|s| s.1 < 135.));
    }

    #[test]
    fn a_tap_means_the_line_under_it() {
        let marks = [
            stroke(Layer::Ink, false, 6., &[(100., 0.), (500., 0.)]),
            stroke(Layer::Draft, false, 6., &[(100., 4.), (500., 4.)]),
            Arc::new(Mark::Frame(dot(100., -200.), dot(600., 200.))),
        ];
        let (picture, things) = all(&marks);
        let tap = |x, y, pen| {
            let found = tapped(&things, &picture, dot(x, y), 14., pen, |_| 0.);
            found.map(|t| t.n)
        };
        assert_eq!(tap(300., 2., Layer::Ink), Some(0));
        assert_eq!(tap(300., 2., Layer::Draft), Some(1));
        assert_eq!(tap(300., 204., Layer::Ink), Some(2));
        assert_eq!(tap(300., 100., Layer::Ink), None);
    }
}

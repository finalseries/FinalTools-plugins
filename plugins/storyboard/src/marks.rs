//! What the arrows and frames look like, in units of the picture. The screen and the copy both fill and draw this.

use crate::board::{Dot, Mark, Note};
use crate::ink;
use crate::sheet::{Area, BLUE, RED};

pub enum Piece {
    /// Filled, and how much of it is seen.
    Fill(Vec<(f32, f32)>, u32, f32),
    /// Drawn this wide, and closed.
    Line(Vec<(f32, f32)>, f32, u32, bool),
}

/// Shorter than this it was a slip of the pen.
pub const SHORT: f32 = 20.;

/// Whether it is large enough to stay.
pub fn stays(mark: &Mark) -> bool {
    match mark {
        Mark::Stroke(stroke) => !stroke.dots.is_empty(),
        Mark::Camera(a, b) => b.far(*a) >= SHORT,
        Mark::Subject(dots) => {
            let long: f32 = dots.windows(2).map(|d| d[1].far(d[0])).sum();
            long >= SHORT
        }
        Mark::Frame(a, b) => (a.x - b.x).abs() >= SHORT && (a.y - b.y).abs() >= SHORT,
        Mark::Words(note) => !note.text.trim().is_empty(),
    }
}

/// How the camera moves when such a mark is drawn, the likelier way first.
pub fn ways(mark: &Mark) -> Option<[&'static str; 2]> {
    Some(match mark {
        Mark::Frame(..) => ["推", "拉"],
        Mark::Camera(a, b) => {
            let (x, y) = (b.x - a.x, b.y - a.y);
            match (x.abs() > y.abs(), x > 0., y > 0.) {
                (true, true, _) => ["右摇", "右移"],
                (true, false, _) => ["左摇", "左移"],
                (false, _, true) => ["下摇", "降"],
                (false, _, false) => ["上摇", "升"],
            }
        }
        _ => return None,
    })
}

/// Strokes have none: they are pixels ([`crate::ink`]). Nor have words, which are letters.
pub fn pieces(mark: &Mark) -> Vec<Piece> {
    if !stays(mark) {
        return Vec::new();
    }
    match mark {
        Mark::Stroke(_) | Mark::Words(_) => Vec::new(),
        Mark::Camera(a, b) => camera(*a, *b),
        Mark::Subject(dots) => subject(dots),
        Mark::Frame(a, b) => frame(*a, *b),
    }
}

/// Where the letters of a note stand.
pub fn base(note: &Note) -> f32 {
    note.at.y + note.size * 0.36
}

/// The area a mark is in. How `wide` a note is, only the one with the font can say.
pub fn area(mark: &Mark, wide: impl Fn(&Note) -> f32) -> Area {
    let around = |dots: &[Dot], more: f32| {
        let side = |of: fn(&Dot) -> f32| {
            let all = || dots.iter().map(of);
            let least = all().fold(f32::MAX, f32::min) - more;
            (least, all().fold(f32::MIN, f32::max) + more - least)
        };
        let ((x, w), (y, h)) = (side(|d| d.x), side(|d| d.y));
        Area { x, y, w, h }
    };
    match mark {
        Mark::Stroke(s) => around(&s.dots, s.width),
        Mark::Camera(a, b) => around(&[*a, *b], (b.far(*a) / 3.).min(34.)),
        Mark::Subject(dots) => around(dots, 17.),
        Mark::Frame(a, b) => around(&[*a, *b], 0.),
        Mark::Words(note) => Area {
            x: note.at.x,
            y: note.at.y - note.size * 0.65,
            w: wide(note),
            h: note.size * 1.3,
        },
    }
}

/// Whether a mark is meant by a press there, which may be off by so much. A frame is held at its edges, for it goes around
/// what else there is.
pub fn meant(mark: &Mark, at: Dot, off: f32, wide: impl Fn(&Note) -> f32) -> bool {
    let near = |dots: &[Dot], half: f32| dots.windows(2).any(|d| gap(at, d[0], d[1]) <= half + off);
    match mark {
        Mark::Stroke(_) => false,
        Mark::Camera(a, b) => near(&[*a, *b], (b.far(*a) / 6.).min(17.)),
        Mark::Subject(dots) => near(dots, 4.),
        Mark::Frame(a, b) => {
            let (right, left) = (Dot { y: a.y, ..*b }, Dot { y: b.y, ..*a });
            near(&[*a, right, *b, left, *a], 2.)
        }
        Mark::Words(_) => {
            let Area { x, y, w, h } = area(mark, wide);
            let more = Area {
                x: x - off,
                y: y - off,
                w: w + off * 2.,
                h: h + off * 2.,
            };
            more.has(at.x, at.y)
        }
    }
}

/// How far a place is from a line between two others.
fn gap(at: Dot, a: Dot, b: Dot) -> f32 {
    let (x, y) = (b.x - a.x, b.y - a.y);
    let long = (x * x + y * y).max(0.01);
    let t = (((at.x - a.x) * x + (at.y - a.y) * y) / long).clamp(0., 1.);
    at.far(Dot {
        x: a.x + x * t,
        y: a.y + y * t,
        p: 0.,
    })
}

/// It somewhere else.
pub fn moved(mark: &Mark, (x, y): (f32, f32)) -> Mark {
    let mut mark = mark.clone();
    let to = |dot: &mut Dot| {
        dot.x += x;
        dot.y += y;
    };
    match &mut mark {
        Mark::Stroke(s) => s.dots.iter_mut().for_each(to),
        Mark::Subject(dots) => dots.iter_mut().for_each(to),
        Mark::Camera(a, b) | Mark::Frame(a, b) => [a, b].into_iter().for_each(to),
        Mark::Words(note) => to(&mut note.at),
    }
    mark
}

fn camera(a: Dot, b: Dot) -> Vec<Piece> {
    let long = b.far(a);
    let (x, y) = ((b.x - a.x) / long, (b.y - a.y) / long);
    let half = (long / 6.).min(17.);
    let neck = long - half * 2.6;
    let shape = [
        (0., -half),
        (neck, -half),
        (neck, -half * 2.),
        (long, 0.),
        (neck, half * 2.),
        (neck, half),
        (0., half),
    ];
    let shape = shape.map(|(u, v)| (a.x + x * u - y * v, a.y + y * u + x * v));
    vec![
        Piece::Fill(shape.into(), 0xffffff, 0.82),
        Piece::Line(shape.into(), 5., RED, true),
    ]
}

fn subject(dots: &[Dot]) -> Vec<Piece> {
    let line = ink::curve(dots, 0, true, 8.);
    let (Some(&end), points) = (line.last(), line.iter().map(|d| (d.x, d.y))) else {
        return Vec::new();
    };
    // The head looks where the last bit of the line goes, not where the hand shook when it was lifted.
    let from = line.iter().rev().find(|d| d.far(end) >= SHORT);
    let from = from.copied().unwrap_or(line[0]);
    let far = end.far(from).max(0.01);
    let (x, y) = ((end.x - from.x) / far, (end.y - from.y) / far);
    let head = [(28., 0.), (-10., 17.), (-10., -17.)];
    let head = head.map(|(u, v)| (end.x + x * u - y * v, end.y + y * u + x * v));
    vec![
        Piece::Line(points.collect(), 8., BLUE, false),
        Piece::Fill(head.into(), BLUE, 1.),
    ]
}

fn frame(a: Dot, b: Dot) -> Vec<Piece> {
    let corners = [(a.x, a.y), (b.x, a.y), (b.x, b.y), (a.x, b.y)];
    let mut all = Vec::new();
    for n in 0..4 {
        let (from, to) = (corners[n], corners[(n + 1) % 4]);
        let long = (to.0 - from.0).abs() + (to.1 - from.1).abs();
        // As many dashes as come nearest to 18 with 12 between, and one at each corner.
        let count = ((long + 12.) / 30.).round().max(1.);
        let dash = (long - 12. * (count - 1.)) / count;
        let at = |far: f32| {
            let t = far / long;
            (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t)
        };
        for n in 0..count as usize {
            let start = n as f32 * (dash + 12.);
            let line = vec![at(start), at(start + dash)];
            all.push(Piece::Line(line, 5., RED, false));
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slips_leave_nothing_and_the_rest_is_drawn() {
        let dot = |x, y| Dot { x, y, p: 0.5 };
        let (a, near, far) = (dot(0., 0.), dot(5., 5.), dot(300., -90.));
        for (mark, seen) in [
            (Mark::Camera(a, near), false),
            (Mark::Camera(a, far), true),
            (Mark::Frame(a, near), false),
            (Mark::Frame(a, far), true),
            (Mark::Subject(vec![a]), false),
            (Mark::Subject(vec![a, near]), false),
            (Mark::Subject(vec![a, near, far]), true),
        ] {
            assert_eq!(!pieces(&mark).is_empty(), seen, "{mark:?}");
            assert_eq!(stays(&mark), seen);
        }
    }

    #[test]
    fn a_mark_is_found_where_it_is_seen_and_goes_as_a_whole() {
        let dot = |x, y| Dot { x, y, p: 0.5 };
        let wide = |note: &Note| note.size * note.text.chars().count() as f32;
        let note = Note {
            at: dot(100., 0.),
            text: "推".into(),
            size: 40.,
            color: 0,
        };
        let (a, b) = (dot(100., 0.), dot(500., 200.));
        for (mark, on, beside) in [
            (Mark::Camera(a, b), dot(300., 105.), dot(300., 200.)),
            (
                Mark::Subject(vec![a, dot(300., 200.), b]),
                dot(400., 205.),
                dot(300., 60.),
            ),
            // Not in the middle of it.
            (Mark::Frame(b, a), dot(105., 100.), dot(300., 100.)),
            (Mark::Words(note), dot(120., 10.), dot(200., 0.)),
        ] {
            assert!(meant(&mark, on, 10., wide), "{mark:?}");
            assert!(!meant(&mark, beside, 10., wide), "{mark:?}");
            assert!(area(&mark, wide).has(on.x, on.y));
            let far = moved(&mark, (1000., -50.));
            let there = dot(on.x + 1000., on.y - 50.);
            assert!(meant(&far, there, 10., wide) && !meant(&far, on, 10., wide));
            let (was, is) = (area(&mark, wide), area(&far, wide));
            assert!((is.x - was.x - 1000.).abs() < 0.1 && (is.w - was.w).abs() < 0.1);
        }
    }

    #[test]
    fn a_frame_is_dashed_from_corner_to_corner() {
        let (a, b) = (
            Dot::default(),
            Dot {
                x: 200.,
                y: 100.,
                p: 0.,
            },
        );
        let mut corners = [(0., 0.), (200., 0.), (200., 100.), (0., 100.)].to_vec();
        for piece in pieces(&Mark::Frame(a, b)) {
            let Piece::Line(line, ..) = piece else {
                panic!("filled");
            };
            corners.retain(|c| !line.iter().any(|p| (p.0 - c.0).hypot(p.1 - c.1) < 0.01));
        }
        assert!(corners.is_empty());
    }
}

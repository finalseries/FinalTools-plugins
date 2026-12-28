//! What the arrows and frames look like, in units of the picture. The screen and the copy both fill and draw this.

use crate::board::{Dot, Mark};
use crate::ink;
use crate::sheet::{BLUE, RED};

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
    }
}

/// Strokes have none: they are pixels ([`crate::ink`]).
pub fn pieces(mark: &Mark) -> Vec<Piece> {
    if !stays(mark) {
        return Vec::new();
    }
    match mark {
        Mark::Stroke(_) => Vec::new(),
        Mark::Camera(a, b) => camera(*a, *b),
        Mark::Subject(dots) => subject(dots),
        Mark::Frame(a, b) => frame(*a, *b),
    }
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

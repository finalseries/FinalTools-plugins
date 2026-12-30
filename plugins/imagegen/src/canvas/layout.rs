//! Where everything is, on the canvas and in the window. All of it is counted: nothing is asked of the screen.

use super::book::{Board, View};
use super::graph::{Draw, Id, Kind, Link, Node};

/// The side of a square drawing and of a square picture. Others are as large, whatever their shape.
pub const DRAW: f32 = 224.;
pub const PICTURE: f32 = 164.;
/// A card of words, and how its text stands in it.
pub const WORDS: f32 = 208.;
pub const PAD: (f32, f32) = (16., 14.);
pub const LETTER: f32 = 14.;
pub const LINE: f32 = 22.;
pub const MOST_LINES: usize = 9;
/// What is written below a drawing, with the gap above it.
pub const BELOW: f32 = 46.;
/// How far from a box its links end.
pub const OFF: f32 = 10.;
/// Between a box and the one that goes on from it.
pub const BESIDE: f32 = 130.;
/// How near and how far it can be seen from.
pub const ZOOM: (f32, f32) = (0.15, 2.5);
/// From farther away nothing can be read.
pub const FAR: f32 = 0.45;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub fn has(&self, (x, y): (f32, f32)) -> bool {
        x >= self.x && y >= self.y && x <= self.x + self.w && y <= self.y + self.h
    }

    pub fn meets(&self, o: &Area) -> bool {
        let x = self.x < o.x + o.w && o.x < self.x + self.w;
        x && self.y < o.y + o.h && o.y < self.y + self.h
    }

    /// Between two corners.
    pub fn between(a: (f32, f32), b: (f32, f32)) -> Area {
        Area {
            x: a.0.min(b.0),
            y: a.1.min(b.1),
            w: (a.0 - b.0).abs(),
            h: (a.1 - b.1).abs(),
        }
    }

    pub fn grown(&self, by: f32) -> Area {
        Area {
            x: self.x - by,
            y: self.y - by,
            w: self.w + 2. * by,
            h: self.h + 2. * by,
        }
    }

    /// The largest one of this shape in the middle of it.
    pub fn holds(&self, (w, h): (f32, f32)) -> Area {
        let k = (self.w / w).min(self.h / h);
        let (w, h) = (w * k, h * k);
        Area {
            x: self.x + (self.w - w) / 2.,
            y: self.y + (self.h - h) / 2.,
            w,
            h,
        }
    }
}

/// As large as a square of that side, in the shape of the picture unless that is a very long one.
fn shaped((w, h): (f32, f32), side: f32) -> (f32, f32) {
    let long = if w > 0. && h > 0. { w / h } else { 1. };
    let long = long.clamp(0.4, 2.5).sqrt();
    ((side * long).round(), (side / long).round())
}

/// The shape a drawing is asked for in, if that is said.
fn wanted(draw: &Draw) -> Option<(f32, f32)> {
    let ratio = draw.shape().ratio.split_once(':')?;
    Some((ratio.0.parse().ok()?, ratio.1.parse().ok()?))
}

/// About so many lines, with the widths of the letters guessed.
fn lines(text: &str) -> usize {
    let room = WORDS - 2. * PAD.0;
    let line = |line: &str| {
        let wide = |c: char| if c.is_ascii() { 0.56 } else { 1. } * LETTER;
        let wide: f32 = line.chars().map(wide).sum();
        ((wide / (room - LETTER)).ceil() as usize).max(1)
    };
    text.lines().map(line).sum::<usize>().clamp(2, MOST_LINES)
}

/// The size of a picture in pixels, as a box has it.
fn pixels(board: &Board, node: &Node) -> Option<(f32, f32)> {
    let size = match &node.kind {
        Kind::Words { .. } => return None,
        Kind::Picture(given) => given.file.as_ref().map(|_| given.size)?,
        Kind::Draw(_) => board.results.get(&node.id)?.now()?.size,
    };
    Some((size.0 as f32, size.1 as f32))
}

pub fn size(board: &Board, node: &Node) -> (f32, f32) {
    let own = pixels(board, node);
    match &node.kind {
        Kind::Words { text } => (WORDS, lines(text) as f32 * LINE + 2. * PAD.1),
        Kind::Picture(_) => shaped(own.unwrap_or((1., 1.)), PICTURE),
        Kind::Draw(draw) => {
            // Until there is one, it is as the picture that is changed.
            let first = || {
                let first = *board.graph.references(node.id).first()?;
                pixels(board, board.graph.node(first)?)
            };
            let own = own.or_else(|| wanted(draw)).or_else(first);
            shaped(own.unwrap_or((1., 1.)), DRAW)
        }
    }
}

pub fn area(board: &Board, node: &Node) -> Area {
    let (w, h) = size(board, node);
    Area {
        x: node.x,
        y: node.y,
        w,
        h,
    }
}

/// With what is written below it.
fn whole(board: &Board, node: &Node) -> Area {
    let area = area(board, node);
    let below = if matches!(node.kind, Kind::Draw(_)) {
        BELOW
    } else {
        0.
    };
    Area {
        h: area.h + below,
        ..area
    }
}

/// Where what goes out of a box begins, and where what goes in ends.
pub fn out(a: &Area) -> (f32, f32) {
    (a.x + a.w + OFF, a.y + a.h / 2.)
}

pub fn into(a: &Area) -> (f32, f32) {
    (a.x - OFF, a.y + a.h / 2.)
}

/// Where a link begins and ends.
pub fn ends(board: &Board, link: Link) -> Option<[(f32, f32); 2]> {
    let area = |id| Some(area(board, board.graph.node(id)?));
    Some([out(&area(link.from)?), into(&area(link.to)?)])
}

/// The two points that bend a link.
pub fn bend([a, b]: [(f32, f32); 2]) -> [(f32, f32); 2] {
    let by = ((b.0 - a.0).abs() / 2.).clamp(46., 260.);
    [(a.0 + by, a.1), (b.0 - by, b.1)]
}

/// How far a place is from a link.
pub fn away(ends: [(f32, f32); 2], at: (f32, f32)) -> f32 {
    let ([a, d], [b, c]) = (ends, bend(ends));
    let on = |n: u8| {
        let t = f32::from(n) / 32.;
        let s = 1. - t;
        let of = |a: f32, b: f32, c: f32, d: f32| {
            s * s * s * a + 3. * s * s * t * b + 3. * s * t * t * c + t * t * t * d
        };
        (of(a.0, b.0, c.0, d.0), of(a.1, b.1, c.1, d.1))
    };
    let far = |n: u8| {
        let (p, q) = (on(n), on(n + 1));
        let (dx, dy) = (q.0 - p.0, q.1 - p.1);
        let length = (dx * dx + dy * dy).max(1e-6);
        let t = ((at.0 - p.0) * dx + (at.1 - p.1) * dy) / length;
        let t = t.clamp(0., 1.);
        (p.0 + t * dx - at.0).hypot(p.1 + t * dy - at.1)
    };
    (0..32).map(far).fold(f32::MAX, f32::min)
}

/// The box there, the one on top.
pub fn over(board: &Board, at: (f32, f32)) -> Option<Id> {
    let mut nodes = board.graph.nodes.iter().rev();
    let near = |n: &&Node| area(board, n).grown(8.).has(at);
    nodes.find(near).map(|n| n.id)
}

/// The nearest place at or below this one where a box of this size is on no other.
pub fn free(board: &Board, (x, mut y): (f32, f32), (w, h): (f32, f32)) -> (f32, f32) {
    loop {
        let own = Area { x, y, w, h }.grown(15.);
        let in_way = board.graph.nodes.iter().map(|n| whole(board, n));
        match in_way
            .filter(|a| a.meets(&own))
            .map(|a| a.y + a.h)
            .reduce(f32::max)
        {
            Some(below) => y = below + 30.,
            None => return (x, y),
        }
    }
}

impl View {
    pub fn world(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (self.x + x / self.k, self.y + y / self.k)
    }

    pub fn screen(&self, (x, y): (f32, f32)) -> (f32, f32) {
        ((x - self.x) * self.k, (y - self.y) * self.k)
    }

    /// Nearer or farther, with what is at this place of the window staying there.
    pub fn zoom(&mut self, at: (f32, f32), by: f32) {
        let before = self.world(at);
        self.k = (self.k * by).clamp(ZOOM.0, ZOOM.1);
        let after = self.world(at);
        self.x += before.0 - after.0;
        self.y += before.1 - after.1;
    }

    /// All of it in this part of a window.
    pub fn fit(board: &Board, room: &Area) -> View {
        let mut all: Option<(f32, f32, f32, f32)> = None;
        for n in &board.graph.nodes {
            let a = whole(board, n);
            let new = (a.x, a.y, a.x + a.w, a.y + a.h);
            all = Some(all.map_or(new, |o| {
                (
                    o.0.min(new.0),
                    o.1.min(new.1),
                    o.2.max(new.2),
                    o.3.max(new.3),
                )
            }));
        }
        let (left, top, right, bottom) = all.unwrap_or((0., 0., 600., 300.));
        let k = (room.w / (right - left)).min(room.h / (bottom - top));
        let k = k.clamp(ZOOM.0, 1.1);
        View {
            x: (left + right) / 2. - (room.x + room.w / 2.) / k,
            y: (top + bottom) / 2. - (room.y + room.h / 2.) / k,
            k,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::book::tests::made;
    use crate::canvas::graph::tests::{draw, words};
    use crate::canvas::graph::Graph;

    fn node(board: &Board, id: Id) -> &Node {
        board.graph.node(id).unwrap()
    }

    #[test]
    fn a_link_goes_from_box_to_box_and_is_found_there() {
        let board = Board::new(Graph::example(&Draw::default()));
        let g = &board.graph;
        for link in &g.links {
            let [a, b] = ends(&board, *link).unwrap();
            let from = area(&board, node(&board, link.from));
            assert_eq!(a.0, from.x + from.w + OFF);
            assert_eq!(b.0, node(&board, link.to).x - OFF);
            assert!(b.0 > a.0 + 40.);
            assert!(away([a, b], a) < 0.1 && away([a, b], b) < 0.1);
            assert!(away([a, b], ((a.0 + b.0) / 2., (a.1 + b.1) / 2.)) < 1.);
            assert!(away([a, b], (a.0, a.1 + 80.)) > 20.);
        }
        let all: Vec<Area> = g.nodes.iter().map(|n| whole(&board, n)).collect();
        for (n, one) in all.iter().enumerate() {
            assert!(all[n + 1..].iter().all(|o| !o.meets(one)));
        }
    }

    #[test]
    fn a_new_box_is_on_no_other() {
        let mut board = Board::new(Graph::default());
        for _ in 0..3 {
            let (x, y) = free(&board, (0., 0.), (DRAW, DRAW));
            board.graph.add(x, y, draw(""));
        }
        let nodes = board.graph.nodes.iter();
        let all: Vec<Area> = nodes.map(|n| whole(&board, n)).collect();
        assert!(!all[0].meets(&all[1]) && !all[1].meets(&all[2]) && !all[0].meets(&all[2]));
        assert_eq!(over(&board, (5., 5.)), Some(1));
        assert_eq!(over(&board, (-9., 5.)), None);
    }

    #[test]
    fn a_drawing_has_the_shape_of_its_picture_or_of_what_is_asked_for() {
        let mut board = Board::new(Graph::default());
        let id = board.graph.add(0., 0., draw(""));
        let of = |board: &Board, id| size(board, node(board, id));
        assert_eq!(of(&board, id), (DRAW, DRAW));
        board.graph.draw_mut(id).unwrap().shape = "2:3".into();
        let (w, h) = of(&board, id);
        assert!((h / w - 1.5).abs() < 0.02);
        let mut wide = made("a", "");
        wide.size = (2048, 1152);
        board.results.entry(id).or_default().add(wide, true);
        let (w, h) = of(&board, id);
        assert!((w / h - 16. / 9.).abs() < 0.02);
        assert!((w * h / (DRAW * DRAW) - 1.).abs() < 0.02, "and is as large");
        // One that goes on from it is like it.
        let next = board.graph.add(600., 0., draw(""));
        board.graph.link(id, next).unwrap();
        assert_eq!(of(&board, next), (w, h));
        let mut long = made("b", "");
        long.size = (10, 4000);
        board.results.entry(id).or_default().add(long, true);
        let (w, h) = of(&board, id);
        assert!(w > 130. && h < 360.);
    }

    #[test]
    fn a_card_is_as_tall_as_its_words() {
        let mut board = Board::new(Graph::default());
        let texts = ["", "猫", &"长".repeat(40), &"长".repeat(4000)];
        let high: Vec<f32> = texts
            .iter()
            .map(|t| {
                let id = board.graph.add(0., 0., words(t));
                size(&board, node(&board, id)).1
            })
            .collect();
        assert_eq!(high[0], high[1]);
        assert!(high[2] > high[1] && high[3] > high[2] && high[3] < 230.);
    }

    #[test]
    fn the_window_stays_where_the_mouse_is() {
        let mut view = View {
            x: -40.,
            y: 7.,
            k: 1.,
        };
        let at = (300., 200.);
        let before = view.world(at);
        view.zoom(at, 1.7);
        let after = view.world(at);
        assert!((before.0 - after.0).abs() < 0.01 && (before.1 - after.1).abs() < 0.01);
        view.zoom(at, 100.);
        assert_eq!(view.k, ZOOM.1);
        let back = view.screen(view.world((12., 34.)));
        assert!((back.0 - 12.).abs() < 0.01 && (back.1 - 34.).abs() < 0.01);
    }

    #[test]
    fn everything_is_in_sight() {
        let mut board = Board::new(Graph::default());
        for n in 0..6 {
            let at = (n as f32 * 900., n as f32 * -300.);
            board.graph.add(at.0, at.1, words("猫"));
        }
        let room = Area {
            x: 300.,
            y: 70.,
            w: 900.,
            h: 600.,
        };
        let view = View::fit(&board, &room);
        for n in &board.graph.nodes {
            let a = area(&board, n);
            let (x, y) = view.screen((a.x, a.y));
            let (r, b) = view.screen((a.x + a.w, a.y + a.h));
            assert!(
                x >= 299. && y >= 69. && r <= 1201. && b <= 671.,
                "{x} {y} {r} {b}"
            );
        }
        View::fit(&Board::default(), &room);
    }

    #[test]
    fn a_picture_lies_whole_in_the_middle() {
        let room = Area {
            x: 10.,
            y: 0.,
            w: 100.,
            h: 100.,
        };
        let a = room.holds((40., 20.));
        assert_eq!((a.x, a.y, a.w, a.h), (10., 25., 100., 50.));
    }
}

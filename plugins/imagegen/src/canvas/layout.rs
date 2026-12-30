//! Where everything of a box is, on the canvas and in the window. All of it is counted: nothing is asked of the screen.

use super::book::{Board, View};
use super::graph::{Id, Kind, Link, Node};

pub const HEAD: f32 = 34.;
pub const PAD: f32 = 12.;
/// The width of a drawing, and of a picture.
pub const DRAW: f32 = 348.;
pub const PICTURE: f32 = 220.;
/// The rows of what goes into a drawing.
pub const ROWS: [f32; 2] = [24., 30.];
pub const GAP: f32 = 8.;
pub const TEXT: f32 = 64.;
pub const CHIPS: f32 = 26.;
pub const FOOT: f32 = 30.;
pub const NAME: f32 = 20.;
/// How far from the middle of a socket a press is on it.
pub const NEAR: f32 = 14.;
/// How near and how far it can be seen from.
pub const ZOOM: (f32, f32) = (0.15, 2.5);

#[derive(Clone, Copy, Debug, PartialEq)]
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

    fn grown(&self, by: f32) -> Area {
        Area {
            x: self.x - by,
            y: self.y - by,
            w: self.w + 2. * by,
            h: self.h + 2. * by,
        }
    }
}

/// What somebody can pull at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Socket {
    Out,
    Words,
    Pictures,
}

/// The height of a picture that is `wide`, neither too flat nor too tall for a box.
fn tall(size: Option<(u32, u32)>, wide: f32, none: f32, (least, most): (f32, f32)) -> f32 {
    match size {
        Some((w, h)) if w > 0 && h > 0 => (wide * h as f32 / w as f32).clamp(least, most).round(),
        _ => none,
    }
}

/// The height of the part with the picture.
pub fn picture(board: &Board, node: &Node) -> f32 {
    match &node.kind {
        Kind::Words { .. } => 0.,
        Kind::Picture(given) => {
            let size = given.file.as_ref().map(|_| given.size);
            tall(size, PICTURE - 2. * PAD, 120., (90., 280.))
        }
        Kind::Draw(_) => {
            let made = board.results.get(&node.id).and_then(|r| r.now());
            let size = made.map(|m| m.size);
            tall(size, DRAW - 2. * PAD, 120., (120., 330.))
        }
    }
}

pub fn size(board: &Board, node: &Node) -> (f32, f32) {
    let picture = picture(board, node);
    match &node.kind {
        Kind::Words { w, h, .. } => (*w, *h),
        Kind::Picture(_) => (PICTURE, HEAD + picture + 4. + NAME + GAP),
        Kind::Draw(_) => {
            let rows = ROWS[0] + ROWS[1];
            let below = GAP + TEXT + GAP + CHIPS + GAP + FOOT + PAD;
            (DRAW, HEAD + rows + 4. + picture + below)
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

/// The middle of a socket, if the box has it.
pub fn socket(board: &Board, node: &Node, which: Socket) -> Option<(f32, f32)> {
    let draws = matches!(node.kind, Kind::Draw(_));
    let first = HEAD + ROWS[0] / 2.;
    let (x, y) = match which {
        Socket::Out => {
            let y = if draws { first } else { HEAD / 2. };
            (size(board, node).0, y)
        }
        Socket::Words if draws => (0., first),
        Socket::Pictures if draws => (0., HEAD + ROWS[0] + ROWS[1] / 2.),
        _ => return None,
    };
    Some((node.x + x, node.y + y))
}

/// Where a link begins and ends.
pub fn ends(board: &Board, link: Link) -> Option<[(f32, f32); 2]> {
    let (from, to) = (board.graph.node(link.from)?, board.graph.node(link.to)?);
    let which = match from.kind {
        Kind::Words { .. } => Socket::Words,
        _ => Socket::Pictures,
    };
    Some([socket(board, from, Socket::Out)?, socket(board, to, which)?])
}

/// The two points that bend a link.
pub fn bend([a, b]: [(f32, f32); 2]) -> [(f32, f32); 2] {
    let by = ((b.0 - a.0).abs() / 2.).clamp(50., 260.);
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
    nodes.find(|n| area(board, n).has(at)).map(|n| n.id)
}

/// The nearest place at or below this one where a box of this size is on no other.
pub fn free(board: &Board, (x, mut y): (f32, f32), (w, h): (f32, f32)) -> (f32, f32) {
    loop {
        let own = Area { x, y, w, h }.grown(15.);
        let in_way = board.graph.nodes.iter().map(|n| area(board, n));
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

    /// All of these boxes in a window of this size, with room for what lies on it.
    pub fn fit(board: &Board, ids: Option<&[Id]>, (w, h): (f32, f32)) -> View {
        let mut all: Option<(f32, f32, f32, f32)> = None;
        for n in &board.graph.nodes {
            if ids.is_none_or(|ids| ids.contains(&n.id)) {
                let a = area(board, n);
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
        }
        let (left, top, right, bottom) = all.unwrap_or((0., 0., 600., 300.));
        let (side, above, below) = (50., 76., 84.);
        let room = ((w - 2. * side).max(100.), (h - above - below).max(100.));
        let k = (room.0 / (right - left)).min(room.1 / (bottom - top));
        let k = k.clamp(ZOOM.0, 1.);
        View {
            x: (left + right) / 2. - w / 2. / k,
            y: (top + bottom) / 2. - (above + room.1 / 2.) / k,
            k,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::book::tests::made;
    use crate::canvas::graph::tests::{draw, words};
    use crate::canvas::graph::{Draw, Graph};

    #[test]
    fn a_link_goes_from_socket_to_socket_and_is_found_there() {
        let board = Board::new(Graph::example(&Draw::default()));
        let g = &board.graph;
        for link in &g.links {
            let [a, b] = ends(&board, *link).unwrap();
            let from = area(&board, g.node(link.from).unwrap());
            assert_eq!(a.0, from.x + from.w);
            assert_eq!(b.0, g.node(link.to).unwrap().x);
            assert!(away([a, b], a) < 0.1 && away([a, b], b) < 0.1);
            assert!(away([a, b], ((a.0 + b.0) / 2., (a.1 + b.1) / 2.)) < 1.);
            assert!(away([a, b], (a.0, a.1 + 80.)) > 20.);
        }
        let all: Vec<Area> = g.nodes.iter().map(|n| area(&board, n)).collect();
        for (n, one) in all.iter().enumerate() {
            assert!(all[n + 1..].iter().all(|o| !o.meets(one)));
        }
    }

    #[test]
    fn a_new_box_is_on_no_other() {
        let mut board = Board::new(Graph::default());
        for _ in 0..3 {
            let (x, y) = free(&board, (0., 0.), (DRAW, 300.));
            board.graph.add(x, y, draw(""));
        }
        let all: Vec<Area> = board.graph.nodes.iter().map(|n| area(&board, n)).collect();
        assert!(!all[0].meets(&all[1]) && !all[1].meets(&all[2]) && !all[0].meets(&all[2]));
        assert_eq!(over(&board, (5., 5.)), Some(1));
        assert_eq!(over(&board, (-5., 5.)), None);
    }

    #[test]
    fn a_drawing_is_as_tall_as_its_picture() {
        let mut board = Board::new(Graph::default());
        let id = board.graph.add(0., 0., draw(""));
        let high = |board: &Board| size(board, board.graph.node(id).unwrap()).1;
        let empty = high(&board);
        let mut wide = made("a", "");
        wide.size = (2048, 1152);
        board.results.entry(id).or_default().add(wide, true);
        let with = high(&board);
        assert!((with - empty - ((DRAW - 2. * PAD) * 9. / 16. - 120.)).abs() < 1.);
        let mut long = made("b", "");
        long.size = (10, 4000);
        board.results.entry(id).or_default().add(long, true);
        assert_eq!(high(&board), empty + 330. - 120.);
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
            board
                .graph
                .add(n as f32 * 900., n as f32 * -300., words("猫"));
        }
        let room = (1200., 800.);
        let view = View::fit(&board, None, room);
        for n in &board.graph.nodes {
            let a = area(&board, n);
            let (x, y) = view.screen((a.x, a.y));
            let (r, b) = view.screen((a.x + a.w, a.y + a.h));
            assert!(
                x >= 49. && y >= 75. && r <= 1151. && b <= 717.,
                "{x} {y} {r} {b}"
            );
        }
        assert_eq!(View::fit(&board, Some(&[1]), room).k, 1.);
        View::fit(&Board::default(), None, room);
    }
}

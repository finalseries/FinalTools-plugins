//! What is done to a picture. The picture itself is never changed: a [`Look`] says which part of it is seen, how it is turned
//! and how large it is, and what lies on it. Marks are kept in the dots of the picture, so they stay where they are whatever
//! is cut off, and can still be moved afterwards.

use std::cmp::Ordering;
use std::sync::Arc;

use tiny_skia::Transform;

use crate::letters::Letters;

pub type Dot = (f32, f32);

/// The longest side a picture can be given.
pub const LONGEST: u32 = 20_000;

/// A part of the picture, in its own dots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    pub fn of(a: Dot, b: Dot) -> Rect {
        Rect {
            left: a.0.min(b.0),
            top: a.1.min(b.1),
            right: a.0.max(b.0),
            bottom: a.1.max(b.1),
        }
    }

    pub fn wide(&self) -> f32 {
        self.right - self.left
    }

    pub fn tall(&self) -> f32 {
        self.bottom - self.top
    }

    pub fn grown(self, by: f32) -> Rect {
        Rect {
            left: self.left - by,
            top: self.top - by,
            right: self.right + by,
            bottom: self.bottom + by,
        }
    }

    pub fn has(&self, p: Dot) -> bool {
        (self.left..=self.right).contains(&p.0) && (self.top..=self.bottom).contains(&p.1)
    }

    pub fn with(self, other: Rect) -> Rect {
        Rect {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    /// The smallest one that has all four corners of this one after `by`.
    pub fn through(self, by: Transform) -> Rect {
        let [a, b] = [(self.left, self.top), (self.right, self.bottom)].map(|p| mapped(by, p));
        let [c, d] = [(self.right, self.top), (self.left, self.bottom)].map(|p| mapped(by, p));
        Rect::of(a, b).with(Rect::of(c, d))
    }
}

pub fn mapped(by: Transform, (x, y): Dot) -> Dot {
    (by.sx * x + by.kx * y + by.tx, by.ky * x + by.sy * y + by.ty)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Pen(Vec<Dot>),
    /// Points to the second.
    Arrow(Dot, Dot),
    Frame(Dot, Dot),
    Words {
        /// The top left corner of the first letter, whichever way that is turned.
        at: Dot,
        text: String,
        letters: Arc<Letters>,
        /// So many quarters to the right, so that it is upright in a picture that was turned.
        turns: u8,
    },
    /// Nothing of what is below is left.
    Cover(Dot, Dot),
    Mosaic(Dot, Dot),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub shape: Shape,
    pub color: [u8; 3],
    /// As it was chosen, for a picture of a usual size.
    pub width: f32,
    /// How many dots one of those is in this picture.
    pub unit: f32,
}

impl Mark {
    /// How wide its line is, in dots.
    pub fn stroke(&self) -> f32 {
        self.width * self.unit
    }

    /// How high its letters are, in dots.
    pub fn letter(&self) -> f32 {
        (16. + 3. * self.width) * self.unit
    }

    /// The side of a square of a mosaic.
    pub fn block(&self) -> f32 {
        (18. * self.unit).round().max(6.)
    }

    /// From letters that are one high to where they are in the picture.
    pub fn letters_to_picture(&self) -> Transform {
        let Shape::Words { at, turns, .. } = &self.shape else {
            return Transform::identity();
        };
        let size = self.letter();
        let (sin, cos) = [(0., 1.), (1., 0.), (0., -1.), (-1., 0.)][usize::from(turns % 4)];
        Transform::from_row(size * cos, size * sin, -size * sin, size * cos, at.0, at.1)
    }

    /// How long the head of an arrow is, and half as wide as it is. A short arrow has a small one.
    pub fn head(&self) -> Dot {
        let stroke = self.stroke();
        let (long, half) = (
            (3.5 * stroke).max(16. * self.unit),
            (2. * stroke).max(9. * self.unit),
        );
        let Shape::Arrow(from, to) = self.shape else {
            return (long, half);
        };
        let far = (to.0 - from.0).hypot(to.1 - from.1);
        let part = (far * 0.8 / long).min(1.);
        (long * part, half * part)
    }

    /// All it may draw on.
    pub fn bounds(&self) -> Rect {
        let half = self.stroke() / 2.;
        match &self.shape {
            Shape::Pen(dots) => {
                let mut dots = dots.iter().map(|d| Rect::of(*d, *d));
                let first = dots.next().unwrap_or_default();
                dots.fold(first, Rect::with).grown(half)
            }
            Shape::Arrow(a, b) => Rect::of(*a, *b).grown(self.head().1.max(half)),
            Shape::Frame(a, b) => Rect::of(*a, *b).grown(half),
            Shape::Cover(a, b) | Shape::Mosaic(a, b) => Rect::of(*a, *b),
            Shape::Words { letters, .. } => {
                let all = Rect::of((0., 0.), (letters.wide, letters.tall));
                all.through(self.letters_to_picture())
            }
        }
    }

    /// Whether somebody who presses here means it. `slack` is how far beside it still counts.
    fn meant(&self, p: Dot, slack: f32) -> bool {
        let near = self.stroke() / 2. + slack;
        match &self.shape {
            Shape::Pen(dots) => match dots.as_slice() {
                [one] => apart(p, *one, *one) <= near,
                dots => dots.windows(2).any(|two| apart(p, two[0], two[1]) <= near),
            },
            Shape::Arrow(a, b) => {
                let (long, half) = self.head();
                apart(p, *a, *b) <= near || apart(p, *b, *b) <= long.max(half)
            }
            Shape::Frame(a, b) => {
                let r = Rect::of(*a, *b);
                r.grown(near).has(p)
                    && !(r.wide().min(r.tall()) > 2. * near && r.grown(-near).has(p))
            }
            _ => self.bounds().grown(slack).has(p),
        }
    }

    pub fn moved(&self, x: f32, y: f32) -> Mark {
        let go = |p: &mut Dot| *p = (p.0 + x, p.1 + y);
        let mut new = self.clone();
        match &mut new.shape {
            Shape::Pen(dots) => dots.iter_mut().for_each(go),
            Shape::Arrow(a, b) | Shape::Frame(a, b) | Shape::Cover(a, b) | Shape::Mosaic(a, b) => {
                go(a);
                go(b);
            }
            Shape::Words { at, .. } => go(at),
        }
        new
    }

    pub fn has_color(&self) -> bool {
        !matches!(self.shape, Shape::Cover(..) | Shape::Mosaic(..))
    }
}

/// How far `p` is from the line between two dots.
fn apart(p: Dot, a: Dot, b: Dot) -> f32 {
    let (x, y) = (b.0 - a.0, b.1 - a.1);
    let long = x * x + y * y;
    let part = if long > 0. {
        (((p.0 - a.0) * x + (p.1 - a.1) * y) / long).clamp(0., 1.)
    } else {
        0.
    };
    (p.0 - a.0 - part * x).hypot(p.1 - a.1 - part * y)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub marks: Vec<Arc<Mark>>,
    pub crop: Area,
    /// So many quarters to the right, of 4.
    pub turns: u8,
    /// How much larger it is than the part that is seen.
    scale: f64,
}

impl Look {
    pub fn new((w, h): (u32, u32)) -> Look {
        Look {
            marks: Vec::new(),
            crop: Area { x: 0, y: 0, w, h },
            turns: 0,
            scale: 1.,
        }
    }

    /// The part that is seen, turned.
    fn part(&self) -> (u32, u32) {
        self.turned(self.crop)
    }

    fn turned(&self, of: Area) -> (u32, u32) {
        match self.turns % 2 {
            0 => (of.w, of.h),
            _ => (of.h, of.w),
        }
    }

    /// How large the picture is that comes of it.
    pub fn size(&self) -> (u32, u32) {
        self.sized(self.crop)
    }

    fn sized(&self, of: Area) -> (u32, u32) {
        let side = |n: u32| ((f64::from(n) * self.scale).round() as u32).max(1);
        let (w, h) = self.turned(of);
        (side(w), side(h))
    }

    /// Whether each dot of it is one of the picture.
    pub fn is_full_size(&self) -> bool {
        self.size() == self.part()
    }

    /// From the picture's own dots to those of what comes of it.
    pub fn transform(&self) -> Transform {
        let ((w, h), part) = (self.size(), self.part());
        let (x, y) = (w as f32 / part.0 as f32, h as f32 / part.1 as f32);
        let (left, top) = (self.crop.x as f32, self.crop.y as f32);
        let (right, bottom) = (left + self.crop.w as f32, top + self.crop.h as f32);
        match self.turns % 4 {
            0 => Transform::from_row(x, 0., 0., y, -left * x, -top * y),
            1 => Transform::from_row(0., y, -x, 0., bottom * x, -left * y),
            2 => Transform::from_row(-x, 0., 0., -y, right * x, bottom * y),
            _ => Transform::from_row(0., -y, x, 0., -top * x, right * y),
        }
    }

    /// The other way.
    pub fn back(&self, p: Dot) -> Dot {
        let other = self.transform().invert().unwrap_or_default();
        mapped(other, p)
    }

    /// How many dots of the picture one dot of what comes of it is.
    pub fn per_dot(&self) -> f32 {
        (1. / self.scale) as f32
    }

    /// All that `mark` draws on, in the picture's dots. What hides something hides whole dots, and those beside them too in
    /// which something of them would be seen once the picture is given another size.
    pub fn drawn(&self, mark: &Mark) -> Rect {
        let at = mark.bounds();
        if mark.has_color() {
            return at;
        }
        let hides = Rect {
            left: at.left.floor(),
            top: at.top.floor(),
            right: at.right.ceil(),
            bottom: at.bottom.ceil(),
        };
        // What was cut off is in no dot that is made, so nothing has to be hidden of it.
        let (left, top) = (self.crop.x as f32, self.crop.y as f32);
        let (right, bottom) = (left + self.crop.w as f32, top + self.crop.h as f32);
        if hides.right <= left || hides.bottom <= top || hides.left >= right || hides.top >= bottom
        {
            return hides;
        }
        let ((w, h), (wide, high)) = (self.size(), self.part());
        let beside = |from: u32, to: u32| match from.cmp(&to) {
            // A dot between others is made of two on each side of it.
            Ordering::Less => 2.,
            Ordering::Equal => 0.,
            // What is touched by a hair is not drawn on, see `whole` in `paint`.
            Ordering::Greater => 0.02 * from as f32 / to as f32,
        };
        let (x, y) = (beside(wide, w), beside(high, h));
        let (x, y) = if self.turns % 2 == 1 { (y, x) } else { (x, y) };
        Rect {
            left: hides.left - x,
            top: hides.top - y,
            right: hides.right + x,
            bottom: hides.bottom + y,
        }
    }

    /// The side of a square of a mosaic, in the picture's dots. However small the picture is made, several dots are one.
    pub fn block(&self, mark: &Mark) -> f32 {
        mark.block().max(6. * self.per_dot())
    }

    /// How many dots a line is to have for each that is chosen: on a large picture it would hardly be seen.
    pub fn unit(&self) -> f32 {
        (self.crop.w.max(self.crop.h) as f32 / 1280.).max(0.5)
    }

    /// Leaves only this part of what comes of it.
    pub fn cut(&mut self, to: Rect) {
        self.crop = self.left_by(to);
    }

    /// What would be left of the picture.
    fn left_by(&self, to: Rect) -> Area {
        let (a, b) = (
            self.back((to.left, to.top)),
            self.back((to.right, to.bottom)),
        );
        let (r, was) = (Rect::of(a, b), self.crop);
        let within = |low: f32, high: f32, from: u32, long: u32| {
            let low = (low.round() as i64).clamp(from.into(), (from + long - 1).into()) as u32;
            let high = (high.round() as i64).clamp((low + 1).into(), (from + long).into()) as u32;
            (low, high - low)
        };
        let (x, w) = within(r.left, r.right, was.x, was.w);
        let (y, h) = within(r.top, r.bottom, was.y, was.h);
        Area { x, y, w, h }
    }

    /// A frame around the dots of the picture that are left by it: only whole ones can be.
    pub fn snapped(&self, to: Rect) -> Rect {
        let left = self.left_by(to);
        let from = (left.x as f32, left.y as f32);
        let to = (from.0 + left.w as f32, from.1 + left.h as f32);
        Rect::of(from, to).through(self.transform())
    }

    /// How large it is once it is cut so.
    pub fn size_of(&self, to: Rect) -> (u32, u32) {
        self.sized(self.left_by(to))
    }

    /// Whether such a frame leaves all of it.
    pub fn is_all(&self, to: Rect) -> bool {
        self.left_by(to) == self.crop
    }

    pub fn turn(&mut self) {
        self.turns = (self.turns + 1) % 4;
    }

    /// What it may be made as wide as, so that no side is longer than is taken.
    pub fn widest(&self) -> u32 {
        let (w, h) = self.part();
        let long = f64::from(w.max(h));
        ((f64::from(w) * f64::from(LONGEST) / long) as u32).max(1)
    }

    /// Makes it so wide, and as high as belongs to that.
    pub fn widen(&mut self, to: u32) {
        let to = to.clamp(1, self.widest().max(self.size().0));
        self.scale = f64::from(to) / f64::from(self.part().0);
    }

    /// The uppermost mark that somebody means who presses here, in the picture's dots. What is inside of a frame is only
    /// taken for it when it is not for another.
    pub fn at(&self, p: Dot, slack: f32) -> Option<usize> {
        let meant = self.marks.iter().rposition(|m| m.meant(p, slack));
        let inside = |m: &Arc<Mark>| matches!(m.shape, Shape::Frame(..)) && m.bounds().has(p);
        meant.or_else(|| self.marks.iter().rposition(inside))
    }
}

/// A look, and the way to it and back.
#[derive(Debug)]
pub struct Steps {
    pub now: Look,
    undo: Vec<Look>,
    redo: Vec<Look>,
}

impl Steps {
    pub fn new(now: Look) -> Steps {
        let (undo, redo) = (Vec::new(), Vec::new());
        Steps { now, undo, redo }
    }

    /// Does something, which can be undone. What changes nothing is no step.
    pub fn step(&mut self, with: impl FnOnce(&mut Look)) {
        let was = self.now.clone();
        with(&mut self.now);
        if self.now != was {
            self.undo.push(was);
            self.redo.clear();
        }
    }

    /// Goes on with the step that was done last, as while something is dragged.
    pub fn amend(&mut self, with: impl FnOnce(&mut Look)) {
        with(&mut self.now);
    }

    pub fn can(&self) -> (bool, bool) {
        (!self.undo.is_empty(), !self.redo.is_empty())
    }

    pub fn undo(&mut self) -> bool {
        let Some(was) = self.undo.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.now, was));
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo.push(std::mem::replace(&mut self.now, next));
        true
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn mark(shape: Shape) -> Mark {
        Mark {
            shape,
            color: [232, 54, 45],
            width: 6.,
            unit: 1.,
        }
    }

    fn near(a: Dot, b: Dot) -> bool {
        (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01
    }

    #[test]
    fn a_place_stays_the_same_however_it_is_cut_turned_and_sized() {
        let mut look = Look::new((400, 300));
        assert_eq!(look.size(), (400, 300));
        look.cut(Rect::of((100., 50.), (300., 250.1)));
        assert_eq!(
            look.crop,
            Area {
                x: 100,
                y: 50,
                w: 200,
                h: 200
            }
        );
        look.cut(Rect::of((0., 0.), (200., 100.)));
        // What was at the top left is at the top right now.
        look.turn();
        assert_eq!(look.size(), (100, 200));
        assert!(near(mapped(look.transform(), (100., 50.)), (100., 0.)));
        look.widen(50);
        assert_eq!(look.size(), (50, 100));
        assert!(near(mapped(look.transform(), (100., 50.)), (50., 0.)));
        for _ in 0..4 {
            look.turn();
            for p in [(100., 50.), (123., 77.), (300., 150.)] {
                assert!(near(look.back(mapped(look.transform(), p)), p));
            }
        }
        // The upper half of what is seen, which is the left one of what it is made from.
        look.cut(Rect::of((0., 0.), (50., 50.)));
        assert_eq!(
            look.crop,
            Area {
                x: 100,
                y: 50,
                w: 100,
                h: 100
            }
        );
        assert_eq!(look.size(), (50, 50));
    }

    #[test]
    fn a_cut_has_a_dot_at_least_and_stays_inside() {
        let mut look = Look::new((40, 30));
        look.cut(Rect::of((-9., -9.), (90., 90.)));
        assert_eq!(look, Look::new((40, 30)));
        look.cut(Rect::of((60., 29.9), (70., 29.95)));
        assert_eq!(
            look.crop,
            Area {
                x: 39,
                y: 29,
                w: 1,
                h: 1
            }
        );
    }

    #[test]
    fn it_is_as_wide_as_asked_and_not_endless() {
        let mut look = Look::new((1000, 333));
        for wide in [1, 7, 333, 999, 1001, 20_000] {
            look.widen(wide);
            assert_eq!(look.size().0, wide);
        }
        look.widen(u32::MAX);
        assert_eq!(look.size().0, LONGEST);
        let mut tall = Look::new((10, 1000));
        tall.widen(u32::MAX);
        assert_eq!(tall.size(), (200, 20_000));
    }

    #[test]
    fn what_is_pressed_is_what_is_meant() {
        let mut look = Look::new((400, 300));
        let marks = [
            Shape::Cover((40., 40.), (60., 60.)),
            Shape::Frame((10., 10.), (200., 200.)),
            Shape::Arrow((300., 20.), (300., 200.)),
            Shape::Pen(vec![(20., 250.), (380., 250.)]),
            Shape::Pen(vec![(330., 60.), (390., 190.)]),
        ];
        look.marks = marks.map(|s| Arc::new(mark(s))).into();
        for (at, is) in [
            ((50., 50.), Some(0)),
            ((10., 100.), Some(1)),
            ((120., 120.), Some(1)),
            ((303., 60.), Some(2)),
            ((306., 195.), Some(2)),
            ((200., 254.), Some(3)),
            ((250., 120.), None),
            // Beside a slanted line, though between its ends.
            ((340., 180.), None),
        ] {
            assert_eq!(look.at(at, 4.), is, "{at:?}");
        }
    }

    #[test]
    fn words_stand_upright_in_a_turned_picture() {
        let mut look = Look::new((400, 300));
        look.turn();
        let at = look.back((50., 60.));
        let letters = Arc::new(Letters::of("字"));
        let words = mark(Shape::Words {
            at,
            text: "字".into(),
            letters: letters.clone(),
            turns: (4 - look.turns) % 4,
        });
        let r = words.bounds().through(look.transform());
        assert!(near((r.left, r.top), (50., 60.)), "{r:?}");
        assert!(near(
            (r.wide(), r.tall()),
            (34. * letters.wide, 34. * letters.tall)
        ));
    }

    #[test]
    fn steps_go_back_and_on_again() {
        let mut steps = Steps::new(Look::new((40, 30)));
        steps.step(|_| ());
        assert_eq!(steps.can(), (false, false));
        steps.step(|l| l.marks.push(Arc::new(mark(Shape::Pen(vec![(1., 1.)])))));
        steps.step(Look::turn);
        assert!(steps.undo() && steps.undo() && !steps.undo());
        assert_eq!(steps.now, Look::new((40, 30)));
        assert!(steps.redo());
        assert_eq!(steps.now.marks.len(), 1);
        steps.step(|l| l.cut(Rect::of((0., 0.), (9., 9.))));
        assert_eq!(steps.can(), (true, false));
    }

    #[test]
    fn a_short_arrow_has_a_small_head() {
        let long = mark(Shape::Arrow((0., 0.), (200., 0.))).head();
        assert_eq!(long, (21., 12.));
        let short = mark(Shape::Arrow((0., 0.), (10., 0.))).head();
        assert!(short.0 <= 8. && short.1 < 5.);
    }
}

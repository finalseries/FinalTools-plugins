//! The frame that says what is left of a picture: how it follows the hand.

use crate::look::{Dot, Rect};

/// No side is made shorter by hand, in dots, unless the picture has no more.
const LEAST: f32 = 8.;

/// The sides that are held. None of them is the whole frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sides {
    pub left: bool,
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
}

impl Sides {
    /// What somebody takes who presses here, if anything. Of a small frame the nearer side.
    pub fn at(frame: Rect, p: Dot, slack: f32) -> Option<Sides> {
        if !frame.grown(slack).has(p) {
            return None;
        }
        let near = |p: f32, low: f32, high: f32| {
            let (a, b) = ((p - low).abs(), (p - high).abs());
            (a < slack && a <= b, b < slack && b < a)
        };
        let (left, right) = near(p.0, frame.left, frame.right);
        let (top, bottom) = near(p.1, frame.top, frame.bottom);
        Some(Sides {
            left,
            top,
            right,
            bottom,
        })
    }

    pub fn any(&self) -> bool {
        self.left || self.top || self.right || self.bottom
    }
}

/// The largest frame of this shape, in the middle. Without one it is the whole picture.
pub fn largest((w, h): (u32, u32), ratio: Option<f32>) -> Rect {
    let (w, h) = (w as f32, h as f32);
    let wide = ratio.map_or(w, |r| w.min(h * r));
    let tall = ratio.map_or(h, |r| h.min(w / r));
    let (left, top) = ((w - wide) / 2., (h - tall) / 2.);
    Rect {
        left,
        top,
        right: left + wide,
        bottom: top + tall,
    }
}

/// The frame after the hand went `by`, never beside the picture.
pub fn pulled(frame: Rect, sides: Sides, by: Dot, ratio: Option<f32>, (w, h): (u32, u32)) -> Rect {
    let (w, h) = (w as f32, h as f32);
    if !sides.any() {
        let x = by.0.clamp(-frame.left, (w - frame.right).max(-frame.left));
        let y = by.1.clamp(-frame.top, (h - frame.bottom).max(-frame.top));
        return Rect {
            left: frame.left + x,
            top: frame.top + y,
            right: frame.right + x,
            bottom: frame.bottom + y,
        };
    }
    let least = |side: f32| LEAST.min(side);
    let mut new = frame;
    if sides.left {
        new.left = (frame.left + by.0).clamp(0., (frame.right - least(w)).max(0.));
    }
    if sides.right {
        new.right = (frame.right + by.0).clamp((frame.left + least(w)).min(w), w);
    }
    if sides.top {
        new.top = (frame.top + by.1).clamp(0., (frame.bottom - least(h)).max(0.));
    }
    if sides.bottom {
        new.bottom = (frame.bottom + by.1).clamp((frame.top + least(h)).min(h), h);
    }
    let Some(ratio) = ratio else {
        return new;
    };
    // What the sides that are held make of it says how large it is. What is opposite stays; what is beside stays in its middle.
    let (across, down) = (sides.left || sides.right, sides.top || sides.bottom);
    let wide = match (across, down) {
        (true, true) => new.wide().max(new.tall() * ratio),
        (true, false) => new.wide(),
        _ => new.tall() * ratio,
    };
    let (x, y) = (
        (frame.left + frame.right) / 2.,
        (frame.top + frame.bottom) / 2.,
    );
    let room_x = match (sides.left, sides.right) {
        (true, _) => frame.right,
        (_, true) => w - frame.left,
        _ => 2. * x.min(w - x),
    };
    let room_y = match (sides.top, sides.bottom) {
        (true, _) => frame.bottom,
        (_, true) => h - frame.top,
        _ => 2. * y.min(h - y),
    };
    let wide = wide.min(room_x).min(room_y * ratio);
    let tall = wide / ratio;
    let along = |low: bool, high: bool, from: f32, to: f32, long: f32| match (low, high) {
        (true, _) => (to - long, to),
        (_, true) => (from, from + long),
        _ => ((from + to - long) / 2., (from + to + long) / 2.),
    };
    let (left, right) = along(sides.left, sides.right, frame.left, frame.right, wide);
    let (top, bottom) = along(sides.top, sides.bottom, frame.top, frame.bottom, tall);
    Rect {
        left,
        top,
        right,
        bottom,
    }
}

/// A new frame, from where it was begun to where the hand is.
pub fn drawn(from: Dot, to: Dot, ratio: Option<f32>, size: (u32, u32)) -> Rect {
    let (w, h) = (size.0 as f32, size.1 as f32);
    let from = (from.0.clamp(0., w), from.1.clamp(0., h));
    let sides = Sides {
        left: to.0 < from.0,
        right: to.0 >= from.0,
        top: to.1 < from.1,
        bottom: to.1 >= from.1,
    };
    let by = (to.0 - from.0, to.1 - from.1);
    pulled(Rect::of(from, from), sides, by, ratio, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (u32, u32) = (400, 300);

    fn rect(left: f32, top: f32, right: f32, bottom: f32) -> Rect {
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn it_follows_the_hand_and_stays_on_the_picture() {
        let frame = rect(50., 50., 150., 150.);
        let all = Sides::default();
        let to = |sides, by| pulled(frame, sides, by, None, SIZE);
        assert_eq!(to(all, (20., -10.)), rect(70., 40., 170., 140.));
        assert_eq!(to(all, (-900., 900.)), rect(0., 200., 100., 300.));
        let corner = Sides {
            right: true,
            bottom: true,
            ..all
        };
        assert_eq!(to(corner, (900., 20.)), rect(50., 50., 400., 170.));
        assert_eq!(to(corner, (-900., -900.)), rect(50., 50., 58., 58.));
    }

    #[test]
    fn its_shape_stays_whatever_is_held() {
        let frame = rect(50., 50., 150., 150.);
        for n in 1..16 {
            let sides = Sides {
                left: n & 1 > 0,
                right: n & 3 == 2,
                top: n & 4 > 0,
                bottom: n & 12 == 8,
            };
            for by in [(30., 10.), (-900., 30.), (900., 900.), (-5., -900.)] {
                let new = pulled(frame, sides, by, Some(1.), SIZE);
                assert!(
                    (new.wide() - new.tall()).abs() < 0.01,
                    "{sides:?} {by:?} {new:?}"
                );
                assert!(new.left >= -0.01 && new.top >= -0.01 && new.wide() > 1.);
                assert!(new.right <= 400.01 && new.bottom <= 300.01);
            }
        }
    }

    #[test]
    fn a_new_one_goes_any_way() {
        assert_eq!(
            drawn((100., 100.), (40., 180.), None, SIZE),
            rect(40., 100., 100., 180.)
        );
        assert_eq!(
            drawn((-5., 100.), (40., 999.), None, SIZE),
            rect(0., 100., 40., 300.)
        );
        let wide = drawn((100., 100.), (180., 110.), Some(16. / 9.), SIZE);
        assert_eq!((wide.wide(), wide.tall()), (80., 45.));
    }

    #[test]
    fn the_largest_is_in_the_middle() {
        assert_eq!(largest(SIZE, None), rect(0., 0., 400., 300.));
        assert_eq!(largest(SIZE, Some(1.)), rect(50., 0., 350., 300.));
        assert_eq!(largest((300, 400), Some(1.)), rect(0., 50., 300., 350.));
    }

    #[test]
    fn a_corner_is_taken_before_the_whole() {
        let frame = rect(50., 50., 150., 150.);
        let at = |p| Sides::at(frame, p, 10.);
        assert_eq!(at((100., 100.)), Some(Sides::default()));
        assert!(at((145., 155.)).is_some_and(|s| s.right && s.bottom && !s.left));
        assert!(at((100., 52.)).is_some_and(|s| s.top && !s.left && !s.right));
        assert_eq!(at((170., 100.)), None);
        // So small that both sides are near.
        let small = Sides::at(rect(50., 50., 58., 58.), (57., 54.), 10.).unwrap();
        assert!(small.right && !small.left);
    }
}

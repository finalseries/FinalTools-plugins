//! Where things are on the ring. All in units of 1/96 inch from its middle, and angles from the top on, to the right.

/// The ring while something is chosen, and what is left of it after.
pub const BIG: f32 = 133.0;
pub const SMALL: f32 = 77.0;
/// Where the words are.
pub const WORDS: f32 = 87.0;
/// Nothing is chosen this near to the middle.
pub const MIDDLE: f32 = 40.0;
/// How wide a picture is.
pub const ICON: f32 = 42.0;
/// Half of the window: there is a shadow around the ring.
pub const HALF: f32 = 179.0;
/// Between the ring and the edge of the screen.
const APART: f32 = 5.0;
/// Beside the ring its parts still count, so far.
const BESIDE: f32 = 14.0;

/// Which of the parts in these directions (in degrees) is there: the nearest, unless there is none on that side.
pub fn at(x: f32, y: f32, ways: impl Iterator<Item = u16>) -> Option<usize> {
    let far = x.hypot(y);
    if far <= MIDDLE {
        return None;
    }
    // Just over half of a quarter, so that four of them leave nothing between.
    let mut best = (0.7, None);
    for (n, way) in ways.enumerate() {
        let (sin, cos) = f32::from(way).to_radians().sin_cos();
        let near = (x * sin - y * cos) / far;
        if near > best.0 {
            best = (near, Some(n));
        }
    }
    best.1
}

/// Where the middle is so that all of it is on the screen: at the pointer, or as near as that goes. All in dots.
pub fn middle(pointer: (i32, i32), scale: f32, screen: (i32, i32, i32, i32)) -> (i32, i32) {
    let (left, top, right, bottom) = screen;
    let half = ((BIG + APART) * scale).ceil() as i32;
    let fit = |at: i32, from: i32, to: i32| {
        if to - from < 2 * half {
            return (from + to) / 2;
        }
        at.clamp(from + half, to - half)
    };
    (fit(pointer.0, left, right), fit(pointer.1, top, bottom))
}

/// How far from the middle files are still over it, in dots: at least to where they came from.
pub fn reach(pointer: (i32, i32), middle: (i32, i32), scale: f32) -> f32 {
    let from = ((pointer.0 - middle.0) as f32).hypot((pointer.1 - middle.1) as f32);
    ((BIG + BESIDE) * scale).max(from + BESIDE * scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_where_its_words_are() {
        let four = [0, 90, 180, 270];
        let six = [0, 45, 90, 180, 270, 315];
        let eight = [0, 45, 90, 135, 180, 225, 270, 315];
        for ways in [&four[..], &six[..], &eight[..]] {
            for (n, way) in ways.iter().enumerate() {
                for off in [-20.0_f32, 0.0, 20.0] {
                    let (sin, cos) = (f32::from(*way) + off).to_radians().sin_cos();
                    let found = at(WORDS * sin, -WORDS * cos, ways.iter().copied());
                    assert_eq!(found, Some(n), "{way} and {off}");
                }
            }
        }
        // Four of them are all around.
        for angle in 0..360 {
            let (sin, cos) = (angle as f32).to_radians().sin_cos();
            assert!(at(80.0 * sin, -80.0 * cos, four.into_iter()).is_some());
        }
        assert_eq!(at(0.0, 0.0, four.into_iter()), None);
        assert_eq!(at(25.0, -25.0, four.into_iter()), None);
        // Nothing is down there.
        assert_eq!(at(0.0, 80.0, [0, 90, 270].into_iter()), None);
        assert_eq!(at(80.0, 0.0, [].into_iter()), None);
    }

    #[test]
    fn all_of_it_is_on_the_screen() {
        let screen = (-1920, 0, 0, 1080);
        assert_eq!(middle((-900, 500), 1.0, screen), (-900, 500));
        assert_eq!(middle((-1920, 1079), 1.0, screen), (-1782, 942));
        assert_eq!(middle((-1, 0), 1.0, screen), (-138, 138));
        assert_eq!(middle((5, 5), 1.0, (0, 0, 200, 200)), (100, 100));
        // From a corner the files are over it all the same.
        assert!(reach((-1920, 1079), (-1782, 942), 1.0) > 194.0);
        assert_eq!(reach((-900, 500), (-900, 500), 2.0), 294.0);
    }
}

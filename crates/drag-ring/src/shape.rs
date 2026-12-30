//! Where things are on the ring. All in units of 1/96 inch from its middle, and angles from the top on, to the right.

use std::f32::consts::TAU;

pub const OUTER: f32 = 121.0;
pub const INNER: f32 = 47.0;
/// The disc in the middle, where nothing is chosen.
pub const MIDDLE: f32 = 42.0;
/// Between two parts.
pub const GAP: f32 = 5.0;
/// For the shadow around it.
pub const EDGE: f32 = 20.0;

/// The first and the last angle of a part. The first of them has its middle at the top.
pub fn angles(n: usize, count: usize) -> (f32, f32) {
    let each = TAU / count as f32;
    let start = (n as f32 - 0.5) * each;
    (start, start + each)
}

/// Which part is there. Beyond the outer edge it still counts, as far as the window goes.
pub fn at(x: f32, y: f32, count: usize) -> Option<usize> {
    if count == 0 || x.hypot(y) < (INNER + MIDDLE) / 2.0 {
        return None;
    }
    let each = TAU / count as f32;
    let angle = x.atan2(-y) + each / 2.0;
    Some((angle.rem_euclid(TAU) / each) as usize % count)
}

/// Where the middle is so that all of it is on the screen: at the pointer, or as near as that goes. All in dots.
pub fn middle(pointer: (i32, i32), half: i32, screen: (i32, i32, i32, i32)) -> (i32, i32) {
    let (left, top, right, bottom) = screen;
    let fit = |at: i32, from: i32, to: i32| {
        if to - from < 2 * half {
            return (from + to) / 2;
        }
        at.clamp(from + half, to - half)
    };
    (fit(pointer.0, left, right), fit(pointer.1, top, bottom))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_part_is_where_it_is_drawn() {
        for count in 1..=6 {
            for n in 0..count {
                let (from, to) = angles(n, count);
                for part in [0.05, 0.5, 0.95] {
                    let angle = from + (to - from) * part;
                    let (x, y) = (80.0 * angle.sin(), -80.0 * angle.cos());
                    assert_eq!(at(x, y, count), Some(n), "{n} of {count} at {part}");
                }
            }
            assert_eq!(at(0.0, 0.0, count), None);
            assert_eq!(at(20.0, -20.0, count), None);
        }
        assert_eq!(at(80.0, 0.0, 0), None);
        // Up, right, down, left.
        assert_eq!(at(0.0, -80.0, 4), Some(0));
        assert_eq!(at(80.0, 0.0, 4), Some(1));
        assert_eq!(at(0.0, 80.0, 4), Some(2));
        assert_eq!(at(-80.0, 0.0, 4), Some(3));
    }

    #[test]
    fn all_of_it_is_on_the_screen() {
        let screen = (-1920, 0, 0, 1080);
        assert_eq!(middle((-900, 500), 130, screen), (-900, 500));
        assert_eq!(middle((-1920, 1079), 130, screen), (-1790, 950));
        assert_eq!(middle((-1, 0), 130, screen), (-130, 130));
        assert_eq!(middle((5, 5), 130, (0, 0, 200, 200)), (100, 100));
    }
}

//! How much of a picture there is room for, before any of it is decoded.

use safe_read::reason::Limit;

use crate::part::{FULL, SIDE, WIDEST};
use crate::turn::Turn;

/// What the process that reads and the strips it hands over may take together. A little less than what it is ended for, and
/// with that no more than what showing one file may take in all.
pub const ROOM: u64 = 248 << 20;
/// Of the file itself.
pub const BYTES: u64 = 400 << 20;
/// Of any picture.
pub const DOTS: u64 = 256_000_000;
/// What is handed over of one that is too large to be shown as it is: more than a copy may have.
const LESS: u64 = 32_000_000;
/// With fewer than so many it is not worth showing.
const LEAST: u64 = 4_000_000;

/// What decoding takes besides what is handed over.
#[derive(Clone, Copy, Debug, Default)]
pub struct Costs {
    pub base: u64,
    /// For each dot of the picture.
    pub each: f64,
}

/// What a picture is decoded for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fit {
    /// No wider than this, the right way up, and with no more dots.
    pub wide: u32,
    pub dots: u64,
    /// So much of the memory is taken by something else.
    pub spare: u64,
    /// If it moves, it is to be seen moving.
    pub plays: bool,
}

impl Fit {
    /// As large as there is room for.
    pub const ALL: Fit = Fit {
        wide: u32::MAX,
        dots: u64::MAX,
        spare: 0,
        plays: true,
    };

    /// The size one is wanted in that is stored like that.
    pub fn of(&self, size: (u32, u32), turn: Turn) -> (u32, u32) {
        if self.wide == u32::MAX && self.dots == u64::MAX {
            return size;
        }
        turn.size(fit(turn.size(size), self.wide, self.dots))
    }
}

/// The size of a picture that is no wider than this and has no more dots. It is never larger than it is.
pub fn fit((width, height): (u32, u32), wide: u32, dots: u64) -> (u32, u32) {
    let (w, h) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let by = (f64::from(wide.clamp(1, SIDE)) / w).min(f64::from(SIDE) / h);
    let least = (dots as f64 / (w * h)).sqrt();
    if by.min(least) >= 1.0 {
        return (width, height);
    }
    let side = |n: f64| {
        // As wide as there is room for, but not one dot more than there may be.
        let side = if least < by {
            n * least
        } else {
            (n * by).round()
        };
        (side as u32).max(1)
    };
    let (w, h, dots) = (side(w), side(h), dots.max(1));
    if u64::from(w) * u64::from(h) <= dots {
        return (w, h);
    }
    // A side that was rounded up made it too much.
    let w = u64::from(w).min(dots) as u32;
    (w, (dots / u64::from(w)) as u32)
}

/// The size it is handed over in, with so many bytes a dot.
pub fn held(
    (width, height): (u32, u32),
    bytes: u64,
    costs: Costs,
    each: usize,
    fit: &Fit,
    turn: Turn,
) -> Result<(u32, u32), Limit> {
    let costs = Costs {
        base: costs.base + fit.spare,
        ..costs
    };
    let dots = u64::from(width) * u64::from(height);
    let over = |most: u64| Limit::Picture {
        width,
        height,
        bytes: BYTES,
        dots: most,
    };
    if bytes > BYTES || dots > DOTS {
        return Err(over(DOTS));
    }
    let free = ROOM as f64 - costs.base as f64 - costs.each * dots as f64;
    let room = (free / each as f64).max(0.0) as u64;
    // Of what is wanted of it.
    let (width, height) = fit.of((width, height), turn);
    let dots = u64::from(width) * u64::from(height);
    if room < dots.min(LEAST) {
        let left = (ROOM - costs.base.min(ROOM)) as f64 - (LEAST * each as u64) as f64;
        return Err(over((left / costs.each.max(1.0)).max(0.0) as u64));
    }
    if dots <= FULL && dots <= room && width.max(height) <= WIDEST {
        return Ok((width, height));
    }
    let by = (LESS.min(room) as f64 / dots as f64).sqrt();
    let by = by.min(f64::from(SIDE) / f64::from(width.max(height)));
    let side = |n: u32| ((f64::from(n) * by) as u32).max(1);
    Ok((side(width), side(height)))
}

/// No picture of what moves has more dots, or only the first one is shown.
pub const MOVING: u64 = 16_000_000;
/// So much of a file that moves is kept in memory while it is played, and of one that is longer nothing.
pub const KEPT: u64 = 64 << 20;
/// Of these four there may be one each: the first, the one that is seen, and two that are next.
const COPIES: u64 = 4;
/// What moves is worth showing also when it is small.
const LEAST_MOVING: u64 = 250_000;

/// The same for one that moves, of which several pictures are there at a time and the file as well.
pub fn moving(size: (u32, u32), bytes: u64, costs: Costs) -> Result<(u32, u32), Limit> {
    let dots = u64::from(size.0) * u64::from(size.1);
    let kept = if bytes <= KEPT { bytes } else { 1 << 20 };
    // And two pieces on their way.
    let free = (ROOM - (8 << 20)) as f64 - (costs.base + kept) as f64 - costs.each * dots as f64;
    let room = (free / (COPIES * 4) as f64).max(0.0) as u64;
    if bytes > BYTES || room < dots.min(LEAST_MOVING) {
        return Err(Limit::Memory(ROOM));
    }
    if dots <= room {
        return Ok(size);
    }
    let by = (room as f64 / dots as f64).sqrt();
    let side = |n: u32| ((f64::from(n) * by) as u32).max(1);
    Ok((side(size.0), side(size.1)))
}

/// The same for one that can only be made smaller by 2, 4 or 8.
pub fn halved(
    size: (u32, u32),
    bytes: u64,
    costs: Costs,
    each: usize,
    spare: u64,
) -> Result<(u32, u32), Limit> {
    let fit = Fit { spare, ..Fit::ALL };
    // What is over any limit.
    let most = held(size, bytes, costs, each, &fit, Turn::NONE)?;
    let by = [2, 4, 8]
        .into_iter()
        .find(|by| size.0.div_ceil(*by) <= most.0);
    let by = by.unwrap_or(8);
    Ok((size.0.div_ceil(by), size.1.div_ceil(by)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(size: (u32, u32), bytes: u64, costs: Costs, each: usize) -> Result<(u32, u32), Limit> {
        super::held(size, bytes, costs, each, &Fit::ALL, Turn::NONE)
    }

    const NONE: Costs = Costs {
        base: 12 << 20,
        each: 0.0,
    };

    #[test]
    fn what_is_at_the_limit_is_shown_and_what_is_over_it_is_not() {
        let full = |size, each| held(size, 1, NONE, each) == Ok(size);
        assert!(full((8_000, 6_500), 3) && full((8_000, 6_500), 4));
        assert!(!full((8_001, 6_500), 3));
        assert!(full((30_000, 1_080), 3));
        assert_eq!(held((12_000, 9_000), 1, NONE, 3), Ok((6_531, 4_898)));
        assert!(held((16_000, 16_000), BYTES, NONE, 4).is_ok());
        let limit = Limit::Picture {
            width: 16_001,
            height: 16_000,
            bytes: BYTES,
            dots: DOTS,
        };
        assert_eq!(held((16_001, 16_000), 1, NONE, 3), Err(limit));
        assert!(held((1, 1), BYTES + 1, NONE, 3).is_err());
        assert_eq!(held((1, 200_000_000), 1, NONE, 3), Ok((1, SIDE)));
        assert!(held((u32::MAX, u32::MAX), 1, NONE, 3).is_err());
    }

    #[test]
    fn one_that_takes_more_is_made_smaller_until_nothing_is_left() {
        let (mut before, mut size) = (u64::MAX, (4_000, 3_000));
        let costs = Costs { base: 0, each: 6.0 };
        assert_eq!(held(size, 1, costs, 3), Ok(size));
        loop {
            size = (size.0 + 400, size.1 + 300);
            match held(size, 1, costs, 3) {
                Ok(held) => {
                    let dots = |s: (u32, u32)| u64::from(s.0) * u64::from(s.1);
                    let takes = dots(held) * 3 + dots(size) * 6;
                    assert!(takes <= ROOM);
                    if held != size {
                        assert!(dots(held) <= before);
                        before = dots(held);
                    }
                }
                Err(Limit::Picture { dots, .. }) => {
                    let has = u64::from(size.0) * u64::from(size.1);
                    assert!(has > dots && has < dots * 11 / 10, "{size:?} {dots}");
                    break;
                }
                Err(other) => panic!("{other:?}"),
            }
        }
        assert!(before < FULL);
    }

    #[test]
    fn one_for_a_page_is_made_no_wider_and_never_larger() {
        for (size, wide, dots, is) in [
            ((4_000, 3_000), 800, u64::MAX, (800, 600)),
            ((800, 600), 800, u64::MAX, (800, 600)),
            ((16, 16), 800, u64::MAX, (16, 16)),
            ((4_000, 1), 800, u64::MAX, (800, 1)),
            ((1, 200_000_000), 800, u64::MAX, (1, SIDE)),
            ((1_000, 4_000), 1_000, 1_000_000, (500, 2_000)),
            ((1_000, 4_000), 0, 1_000_000, (1, 4)),
            ((3, 3), 3, 0, (1, 1)),
            // Rounded, it would have one row more.
            ((4_096, 8_105), 2_048, 8_300_000, (2_048, 4_052)),
            ((3, 1_000), 2, 1, (1, 1)),
        ] {
            assert_eq!(fit(size, wide, dots), is, "{size:?} {wide} {dots}");
        }
        let page = Fit {
            wide: 800,
            dots: 8_000_000,
            spare: 0,
            plays: false,
        };
        // One that is stored on its side is as wide as it is stored high.
        assert_eq!(page.of((4_000, 3_000), Turn::of(6)), (1_067, 800));
        assert_eq!(page.of((4_000, 3_000), Turn::of(3)), (800, 600));
    }

    #[test]
    fn what_is_decoded_for_a_page_takes_no_more_room_than_that() {
        let page = Fit {
            wide: 800,
            dots: 8_000_000,
            spare: 100 << 20,
            plays: false,
        };
        let held = |costs, fit| super::held((16_000, 16_000), 1, costs, 3, &fit, Turn::NONE);
        assert_eq!(held(NONE, page), Ok((800, 800)));
        // Without the memory for decoding it there is no such size.
        let kept = Costs {
            base: 12 << 20,
            each: 0.5,
        };
        assert_eq!(held(kept, page), Ok((800, 800)));
        let kept = Costs { each: 0.6, ..kept };
        assert!(held(kept, page).is_err());
        assert_eq!(held(kept, Fit { spare: 0, ..page }), Ok((800, 800)));
        // And with only a little left it is smaller than it is wanted.
        let wants = Fit {
            wide: 8_000,
            dots: 40_000_000,
            ..page
        };
        let less = held(
            NONE,
            Fit {
                spare: 200 << 20,
                ..wants
            },
        )
        .unwrap();
        let takes = u64::from(less.0) * u64::from(less.1) * 3;
        assert!(takes <= 36 << 20 && takes > 34 << 20, "{less:?}");
    }
}

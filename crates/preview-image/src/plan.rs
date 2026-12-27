//! How much of a picture there is room for, before any of it is decoded.

use safe_read::reason::Limit;

use crate::part::{FULL, SIDE, WIDEST};

/// What the process that reads and the strips it hands over may take together. A little less than what it is ended for, and
/// with that no more than what showing one file may take in all.
const ROOM: u64 = 248 << 20;
/// Of the file itself.
pub const BYTES: u64 = 400 << 20;
/// Of any picture.
const DOTS: u64 = 256_000_000;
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

/// The size it is handed over in, with so many bytes a dot.
pub fn held(
    (width, height): (u32, u32),
    bytes: u64,
    costs: Costs,
    each: usize,
) -> Result<(u32, u32), Limit> {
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
) -> Result<(u32, u32), Limit> {
    // What is over any limit.
    let most = held(size, bytes, costs, each)?;
    let by = [2, 4, 8]
        .into_iter()
        .find(|by| size.0.div_ceil(*by) <= most.0);
    let by = by.unwrap_or(8);
    Ok((size.0.div_ceil(by), size.1.div_ceil(by)))
}

#[cfg(test)]
mod tests {
    use super::*;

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
}

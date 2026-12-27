//! How a picture comes from the process that reads to the one with the window: in strips, from the first row on, and before
//! each the same few numbers. Whoever reads the file may have been taken over by it, so nothing here is believed unseen.

use safe_read::kind::Format;

use crate::turn::Turn;

/// The most dots that are shown as they are.
pub const FULL: u64 = 52_000_000;
/// The longest side that is.
pub const SIDE: u32 = 16_384;
/// No row of a strip is longer, so that one always fits in a part.
pub const WIDEST: u32 = 1_000_000;

/// How many bytes are before the dots.
pub const HEAD: usize = 4 * NUMBERS;
const NUMBERS: usize = 11;

/// What all strips of a picture have in common.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sheet {
    /// As it is in the file, before it is turned.
    pub size: (u32, u32),
    /// Of what is in the strips: smaller if the whole does not fit in the memory there is for it.
    pub held: (u32, u32),
    pub turn: Turn,
    pub format: Format,
    /// How many pictures the file has, and which of them this is, from 1 on.
    pub count: u32,
    pub which: u32,
    /// They are to be seen one after another.
    pub moves: bool,
}

/// Some rows. Three bytes a dot, blue first; or four with how much is seen of it, by which the others are not multiplied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strip<'a> {
    pub y: u32,
    pub rows: u32,
    pub clear: bool,
    pub dots: &'a [u8],
}

pub fn bytes_of(clear: bool) -> usize {
    if clear {
        4
    } else {
        3
    }
}

/// Writes what comes before the dots.
pub fn begin(to: &mut [u8], sheet: &Sheet, y: u32, rows: u32, clear: bool) {
    let format = Format::ALL.iter().position(|f| *f == sheet.format);
    let numbers: [u32; NUMBERS] = [
        sheet.size.0,
        sheet.size.1,
        sheet.held.0,
        sheet.held.1,
        sheet.turn.number().into(),
        format.unwrap_or_default() as u32,
        sheet.count,
        sheet.which,
        u32::from(sheet.moves) | u32::from(clear) << 1,
        y,
        rows,
    ];
    for (to, n) in to.as_chunks_mut::<4>().0.iter_mut().zip(numbers) {
        *to = n.to_le_bytes();
    }
}

/// None unless all of it goes together.
pub fn read(part: &[u8]) -> Option<(Sheet, Strip<'_>)> {
    let (head, dots) = part.split_at_checked(HEAD)?;
    let numbers = head.as_chunks::<4>().0.iter();
    let mut numbers = numbers.map(|n| u32::from_le_bytes(*n));
    let mut next = || numbers.next();
    let sheet = Sheet {
        size: (next()?, next()?),
        held: (next()?, next()?),
        turn: Turn::exactly(next()?)?,
        format: *Format::ALL.get(next()? as usize)?,
        count: next()?,
        which: next()?,
        moves: false,
    };
    let (how, y, rows) = (next()?, next()?, next()?);
    let clear = how & 2 != 0;
    let sheet = Sheet {
        moves: how & 1 != 0,
        ..sheet
    };
    let (w, h) = sheet.held;
    let fits = (1..=sheet.size.0.min(WIDEST)).contains(&w)
        && (1..=sheet.size.1.min(WIDEST)).contains(&h)
        && u64::from(w) * u64::from(h) <= FULL
        && (1..=sheet.count).contains(&sheet.which)
        && how < 4
        && rows > 0
        && y.checked_add(rows).is_some_and(|end| end <= h);
    let length = u64::from(w) * u64::from(rows) * bytes_of(clear) as u64;
    let strip = Strip {
        y,
        rows,
        clear,
        dots,
    };
    (fits && length == dots.len() as u64).then_some((sheet, strip))
}

#[cfg(test)]
pub fn whole(sheet: &Sheet, y: u32, clear: bool, dots: &[u8]) -> Vec<u8> {
    let mut part = vec![0; HEAD];
    let row = sheet.held.0 as usize * bytes_of(clear);
    begin(&mut part, sheet, y, (dots.len() / row) as u32, clear);
    part.extend(dots);
    part
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const SHEET: Sheet = Sheet {
        size: (4, 3),
        held: (2, 2),
        turn: Turn::NONE,
        format: Format::Tiff,
        count: 3,
        which: 1,
        moves: false,
    };

    #[test]
    fn a_strip_crosses_as_it_is() {
        for (clear, moves) in [(false, false), (true, false), (false, true), (true, true)] {
            let sheet = Sheet { moves, ..SHEET };
            let dots: Vec<u8> = (0..2 * bytes_of(clear) as u8).collect();
            let part = whole(&sheet, 1, clear, &dots);
            let (same, strip) = read(&part).unwrap();
            assert_eq!(same, sheet);
            assert_eq!((strip.y, strip.rows, strip.clear), (1, 1, clear));
            assert_eq!(strip.dots, dots);
        }
    }

    #[test]
    fn numbers_that_do_not_go_together_are_no_strip() {
        let good = whole(&SHEET, 0, false, &[7; 12]);
        assert!(read(&good).is_some());
        for n in 0..good.len() {
            assert!(read(&good[..n]).is_none(), "{n}");
        }
        let with = |at: usize, number: u32| {
            let mut part = good.clone();
            part[at * 4..][..4].copy_from_slice(&number.to_le_bytes());
            part
        };
        for (at, number) in [
            (0, 0),
            (0, 1),
            (1, 1),
            (2, 0),
            (2, 3),
            (2, u32::MAX),
            (3, 0),
            (3, u32::MAX),
            (4, 0),
            (4, 9),
            (5, 99),
            (6, 0),
            (7, 0),
            (7, 4),
            (8, 2),
            (8, 4),
            (9, 1),
            (9, u32::MAX),
            (10, 0),
            (10, 1),
            (10, u32::MAX),
        ] {
            assert!(read(&with(at, number)).is_none(), "{at}: {number}");
        }
    }
}

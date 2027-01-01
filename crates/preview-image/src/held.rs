//! The strips of a picture that came, and any part of it at any size, the right way up.

use std::ops::Range;
use std::sync::Arc;

use crate::grain::{dot, Axis};
use crate::part::{self, bytes_of, Sheet, HEAD, SIDE};

/// The strips are not copied: they are the ones that came.
#[derive(Clone, Debug)]
pub struct Held {
    pub sheet: Sheet,
    strips: Vec<Piece>,
    /// How many rows there are.
    rows: u32,
}

#[derive(Clone, Debug)]
struct Piece {
    y: u32,
    clear: bool,
    part: Arc<[u8]>,
}

/// Rows of dots, from anywhere.
trait Rows: Sync {
    /// None of what is not there.
    fn row(&self, y: u32) -> Option<(&[u8], bool)>;
}

/// Some of a picture that was made smaller.
struct Smaller {
    size: (u32, u32),
    dots: Vec<u8>,
}

impl Rows for Smaller {
    fn row(&self, y: u32) -> Option<(&[u8], bool)> {
        let row = self.size.0 as usize * 4;
        Some((self.dots.get(y as usize * row..)?.get(..row)?, true))
    }
}

impl Rows for Held {
    fn row(&self, y: u32) -> Option<(&[u8], bool)> {
        if y >= self.rows {
            return None;
        }
        let n = self.strips.partition_point(|s| s.y <= y);
        let strip = self.strips.get(n.checked_sub(1)?)?;
        let row = self.sheet.held.0 as usize * bytes_of(strip.clear);
        let from = HEAD + (y - strip.y) as usize * row;
        Some((strip.part.get(from..from + row)?, strip.clear))
    }
}

/// The size `size` is shown in at most: a longer side than [`SIDE`] is not.
pub fn shown(size: (u32, u32)) -> (u32, u32) {
    let longest = size.0.max(size.1);
    if longest <= SIDE {
        return size;
    }
    let by = |n: u32| (u64::from(n) * u64::from(SIDE) / u64::from(longest)).max(1) as u32;
    (by(size.0), by(size.1))
}

impl Held {
    /// By the first of them. None if that is no strip.
    pub fn new(part: &Arc<[u8]>) -> Option<Held> {
        let (sheet, _) = part::read(part)?;
        let mut held = Held {
            sheet,
            strips: Vec::new(),
            rows: 0,
        };
        held.add(part).then_some(held)
    }

    /// False, and nothing is added, unless it is the next one of the same picture.
    pub fn add(&mut self, part: &Arc<[u8]>) -> bool {
        let Some((sheet, strip)) = part::read(part) else {
            return false;
        };
        if sheet != self.sheet || strip.y != self.rows {
            return false;
        }
        self.rows += strip.rows;
        self.strips.push(Piece {
            y: strip.y,
            clear: strip.clear,
            part: part.clone(),
        });
        true
    }

    /// The right way up.
    pub fn size(&self) -> (u32, u32) {
        self.sheet.turn.size(self.sheet.size)
    }

    /// Whether what is seen has fewer dots than the file.
    pub fn is_less(&self) -> bool {
        self.sheet.held != self.sheet.size || shown(self.sheet.held) != self.sheet.held
    }

    pub fn has_all(&self) -> bool {
        self.rows == self.sheet.held.1
    }

    /// Whether anything can be seen through it: what is missing as well.
    pub fn is_clear(&self) -> bool {
        !self.has_all() || self.strips.iter().any(|s| s.clear)
    }

    /// How many rows came, as they are stored.
    pub fn rows(&self) -> u32 {
        self.rows
    }

    /// How large it is with the dots that are there, the right way up.
    pub fn held(&self) -> (u32, u32) {
        self.sheet.turn.size(self.sheet.held)
    }

    /// Which part of it is there already when all of it is `to` large.
    pub fn there(&self, to: (u32, u32)) -> (Range<u32>, Range<u32>) {
        let turn = self.sheet.turn;
        let swaps = turn.swaps();
        let whole = if swaps { to.0 } else { to.1 };
        let part = u64::from(whole) * u64::from(self.rows) / u64::from(self.sheet.held.1);
        let part = part as u32;
        let part = if turn.flips_columns() {
            whole - part..whole
        } else {
            0..part
        };
        if swaps {
            (part, 0..to.1)
        } else {
            (0..to.0, part)
        }
    }

    /// The dots of `at` when all of it is `to` large, four bytes each: what is not there is as clear as glass. `rough` is
    /// soon done.
    pub fn draw(&self, to: (u32, u32), at: (Range<u32>, Range<u32>), rough: bool, into: &mut [u8]) {
        self.make(self.sheet.held, to, at, rough, into);
    }

    /// Whole rows of a still at the size held. Upright strips need only the missing alpha bytes.
    pub(crate) fn draw_rows(&self, rows: Range<u32>, into: &mut [u8]) {
        let size = self.held();
        if self.sheet.turn != crate::turn::Turn::NONE || !self.has_all() {
            return self.draw(size, (0..size.0, rows), false, into);
        }
        let stride = size.0 as usize * 4;
        assert_eq!(into.len(), rows.len() * stride);
        for (y, to) in rows.zip(into.chunks_exact_mut(stride)) {
            let Some((from, clear)) = self.row(y) else {
                to.fill(0);
                continue;
            };
            if clear {
                to.copy_from_slice(from);
            } else {
                let pixels = from.as_chunks::<3>().0;
                for (&[b, g, r], dot) in pixels.iter().zip(to.as_chunks_mut::<4>().0) {
                    *dot = [b, g, r, 255];
                }
            }
        }
    }

    /// The same as it is shown: no more is seen than of one with sides of [`SIDE`].
    pub fn draw_shown(
        &self,
        to: (u32, u32),
        at: (Range<u32>, Range<u32>),
        rough: bool,
        into: &mut [u8],
    ) {
        self.make(shown(self.sheet.held), to, at, rough, into);
    }

    fn make(
        &self,
        grid: (u32, u32),
        to: (u32, u32),
        at: (Range<u32>, Range<u32>),
        rough: bool,
        into: &mut [u8],
    ) {
        const ENOUGH: usize = 1 << 18;
        let width = at.0.len();
        assert_eq!(into.len(), width * at.1.len() * 4);
        if into.is_empty() {
            return;
        }
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
        let threads = if into.len() < ENOUGH { 1 } else { threads };
        let rows = at.1.len().div_ceil(threads);
        std::thread::scope(|scope| {
            let mut y = at.1.start;
            for some in into.chunks_mut(rows * width * 4) {
                let part = y..y + (some.len() / width / 4) as u32;
                y = part.end;
                let columns = at.0.clone();
                let make = move || self.make_some(grid, to, (columns, part), rough, some);
                if threads == 1 {
                    make();
                } else {
                    scope.spawn(make);
                }
            }
        });
    }

    fn make_some(
        &self,
        grid: (u32, u32),
        to: (u32, u32),
        at: (Range<u32>, Range<u32>),
        rough: bool,
        into: &mut [u8],
    ) {
        let turn = self.sheet.turn;
        let held = self.sheet.held;
        // From here on as it is stored.
        let (to, at) = (turn.size(to), turn.size(at));
        // At their edges it is the same whether this is done in two steps or one, unless each dot is to be seen.
        let twice = !rough && grid != held && (to.0 > grid.0 || to.1 > grid.1);
        let from = if twice { grid } else { held };
        let columns = Axis::new(from.0, to.0, at.0, turn.flips_rows(), rough);
        let rows = Axis::new(from.1, to.1, at.1, turn.flips_columns(), rough);
        if !twice {
            return make(self, &columns, &rows, turn.swaps(), into);
        }
        let (across, down) = (columns.reach(), rows.reach());
        let size = (across.len() as u32, down.len() as u32);
        let mut smaller = Smaller {
            size,
            dots: vec![0; size.0 as usize * size.1 as usize * 4],
        };
        let (left, top) = (across.start, down.start);
        let each = Axis::new(held.0, grid.0, across, false, false);
        let every = Axis::new(held.1, grid.1, down, false, false);
        make(self, &each, &every, false, &mut smaller.dots);
        make(
            &smaller,
            &columns.from(left),
            &rows.from(top),
            turn.swaps(),
            into,
        );
    }
}

fn make(from: &impl Rows, columns: &Axis, rows: &Axis, swaps: bool, into: &mut [u8]) {
    let into = into.as_chunks_mut::<4>().0;
    let (w, h) = (columns.len(), rows.len());
    // Where the first dot of a row goes, and each after it.
    let (down, right) = if swaps { (1, h) } else { (w, 1) };
    if columns.is_plain() && rows.is_plain() {
        for y in 0..h {
            let Some((row, clear)) = from.row(rows.at(y).0) else {
                (0..w).for_each(|x| into[y * down + x * right] = [0; 4]);
                continue;
            };
            if clear {
                let row = row.as_chunks::<4>().0;
                for x in 0..w {
                    into[y * down + x * right] = row[columns.at(x).0 as usize];
                }
            } else {
                let row = row.as_chunks::<3>().0;
                for x in 0..w {
                    let [b, g, r] = row[columns.at(x).0 as usize];
                    into[y * down + x * right] = [b, g, r, 255];
                }
            }
        }
        return;
    }
    let mut sums = vec![[0.0; 4]; w];
    for y in 0..h {
        sums.fill([0.0; 4]);
        let (first, shares) = rows.at(y);
        for (n, share) in shares.iter().enumerate() {
            if let Some((row, clear)) = from.row(first + n as u32) {
                columns.add(row, clear, *share, &mut sums);
            }
        }
        for (x, sum) in sums.iter().enumerate() {
            into[y * down + x * right] = dot(*sum);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::turn::Turn;
    use safe_read::kind::Format;

    fn sheet(size: (u32, u32), turn: u32) -> Sheet {
        Sheet {
            size,
            held: size,
            turn: Turn::of(turn),
            format: Format::Png,
            count: 1,
            which: 1,
            moves: false,
        }
    }

    /// Every dot says where it is.
    fn numbered(size: (u32, u32), turn: u32, rows: u32) -> Held {
        let sheet = sheet(size, turn);
        let mut held: Option<Held> = None;
        let mut y = 0;
        while y < size.1 {
            let n = rows.min(size.1 - y);
            let clear = (y / rows) % 2 == 1;
            let mut dots = Vec::new();
            for y in y..y + n {
                for x in 0..size.0 {
                    dots.extend([x as u8, y as u8, (x >> 8 ^ y >> 8) as u8]);
                    dots.extend(clear.then_some(255));
                }
            }
            let part: Arc<[u8]> = part::whole(&sheet, y, clear, &dots).into();
            match &mut held {
                None => held = Held::new(&part),
                Some(held) => assert!(held.add(&part)),
            }
            y += n;
        }
        held.unwrap()
    }

    fn all(held: &Held, to: (u32, u32)) -> Vec<[u8; 4]> {
        let mut dots = vec![1; (to.0 * to.1 * 4) as usize];
        held.draw(to, (0..to.0, 0..to.1), false, &mut dots);
        dots.as_chunks::<4>().0.to_vec()
    }

    #[test]
    fn all_eight_ways_are_turned_as_they_are_to_be_seen() {
        let (w, h) = (5, 3);
        for turn in 1..=8 {
            let held = numbered((w, h), turn, 2);
            let size = held.size();
            assert_eq!(size, if turn > 4 { (h, w) } else { (w, h) });
            let dots = all(&held, size);
            // Where the first dot that is stored is seen, and which way its row goes.
            let last = (size.0 - 1, size.1 - 1);
            let (first, next) = match turn {
                1 => ((0, 0), (1, 0)),
                2 => ((last.0, 0), (last.0 - 1, 0)),
                3 => (last, (last.0 - 1, last.1)),
                4 => ((0, last.1), (1, last.1)),
                5 => ((0, 0), (0, 1)),
                6 => ((last.0, 0), (last.0, 1)),
                7 => (last, (last.0, last.1 - 1)),
                _ => ((0, last.1), (0, last.1 - 1)),
            };
            let at = |(x, y): (u32, u32)| dots[(y * size.0 + x) as usize];
            assert_eq!(at(first), [0, 0, 0, 255], "{turn}");
            assert_eq!(at(next), [1, 0, 0, 255], "{turn}");
            let end = |n, last| if n == 0 { last } else { 0 };
            let opposite = (end(first.0, last.0), end(first.1, last.1));
            assert_eq!(at(opposite), [4, 2, 0, 255], "{turn}");
        }
    }

    #[test]
    fn a_part_is_as_in_the_whole_at_any_size() {
        for turn in [1, 3, 6] {
            let held = numbered((300, 200), turn, 37);
            for by in [0.2, 0.61, 1.0, 1.4, 3.0] {
                let size = held.size();
                let to = (
                    (f64::from(size.0) * by) as u32,
                    (f64::from(size.1) * by) as u32,
                );
                let whole = all(&held, to);
                let at = (to.0 / 3..to.0 / 2, to.1 / 4..to.1 - 1);
                let mut part = vec![0; at.0.len() * at.1.len() * 4];
                held.draw(to, at.clone(), false, &mut part);
                let mut part = part.as_chunks::<4>().0.iter();
                for y in at.1 {
                    for x in at.0.clone() {
                        let is = whole[(y * to.0 + x) as usize];
                        assert_eq!(*part.next().unwrap(), is, "{turn} {by} {x} {y}");
                    }
                }
            }
        }
    }

    #[test]
    fn still_rows_match_drawing_across_strips_and_turns() {
        for turn in 1..=8 {
            let held = numbered((257, 259), turn, 113);
            let (w, h) = held.held();
            let most = crate::still::rows(w);
            let mut drawn = Vec::new();
            for y in (0..h).step_by(most) {
                let rows = y..h.min(y + most as u32);
                let mut part = vec![0; w as usize * rows.len() * 4];
                held.draw_rows(rows, &mut part);
                drawn.extend_from_slice(part.as_chunks::<4>().0);
            }
            assert_eq!(drawn, all(&held, (w, h)), "{turn}");
        }
    }

    #[test]
    fn what_is_seen_through_does_not_colour_the_rest() {
        let sheet = sheet((2, 1), 1);
        // One that is not seen has any colour.
        let dots = [255, 0, 0, 0, 0, 0, 200, 255];
        let held = Held::new(&part::whole(&sheet, 0, true, &dots).into()).unwrap();
        assert!(held.is_clear());
        assert_eq!(all(&held, (1, 1)), [[0, 0, 200, 128]]);
        assert_eq!(all(&held, (2, 1)), [[255, 0, 0, 0], [0, 0, 200, 255]]);
        let mut row = [0; 8];
        held.draw_rows(0..1, &mut row);
        assert_eq!(row, dots);
    }

    #[test]
    fn what_did_not_come_is_empty() {
        let sheet = sheet((2, 4), 1);
        let mut held = Held::new(&part::whole(&sheet, 0, false, &[9; 12]).into()).unwrap();
        assert!(!held.has_all());
        let dots = all(&held, (2, 4));
        let mut rows = [1; 32];
        held.draw_rows(0..4, &mut rows);
        assert_eq!(rows.as_chunks::<4>().0, dots);
        assert!(dots[..4].iter().all(|d| *d == [9, 9, 9, 255]));
        assert!(dots[4..].iter().all(|d| *d == [0; 4]));
        // Not the next one, or not of this picture.
        let other = Sheet {
            which: 1,
            count: 2,
            ..sheet
        };
        assert!(!held.add(&part::whole(&sheet, 0, false, &[9; 6]).into()));
        assert!(!held.add(&part::whole(&sheet, 3, false, &[9; 6]).into()));
        assert!(!held.add(&part::whole(&other, 2, false, &[9; 6]).into()));
        assert!(held.add(&part::whole(&sheet, 2, false, &[9; 12]).into()));
        assert!(held.has_all());
        held.draw_rows(0..4, &mut rows);
        assert_eq!(rows.as_chunks::<4>().0, all(&held, (2, 4)));
    }

    #[test]
    fn one_that_is_long_is_seen_with_fewer_dots_and_held_with_all() {
        assert_eq!(shown((1_080, SIDE)), (1_080, SIDE));
        assert_eq!(shown((1_080, SIDE + 1)), (1_079, SIDE));
        assert_eq!(shown((30_000, 1_080)), (SIDE, 589));
        assert_eq!(shown((1, u32::MAX)), (1, SIDE));
        let size = (3, 20_000);
        let held = numbered(size, 1, 999);
        assert!(held.is_less());
        assert_eq!(all(&held, size)[3 * 256], [0, 0, 1, 255]);
        // As large as it is, two of what is seen are never more than one of what is shown.
        let mut seen = vec![0; 3 * 20_000 * 4];
        held.draw_shown(size, (0..3, 0..20_000), false, &mut seen);
        let (mut runs, mut last) = (0, [0; 4]);
        for row in seen.chunks(12) {
            let dot = [row[0], row[1], row[2], row[3]];
            runs += u32::from(dot != last);
            last = dot;
        }
        assert!(runs > 10_000, "{runs}");
        assert_eq!(&seen[..4], [0, 0, 0, 255]);
    }
}

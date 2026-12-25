//! Hands a picture over, row by row, smaller if it has to be.

use safe_read::worker::{Out, MAX_PART};

use crate::color::Paint;
use crate::grain::{dot, Axis};
use crate::part::{self, bytes_of, Sheet, HEAD};

/// So many rows are handed over at a time, if they fit.
const ROWS: usize = 256;

pub struct Send<'a, 'b> {
    out: &'a mut Out<'b>,
    sheet: Sheet,
    paint: Paint,
    smaller: Option<Smaller>,
    /// The row that is made of what came.
    row: Vec<u8>,
    /// What is handed over next.
    strip: Vec<u8>,
    /// How many rows that has, and how many it takes.
    rows: usize,
    most: usize,
    /// And where it begins.
    y: u32,
}

impl<'a, 'b> Send<'a, 'b> {
    /// The rows that come are `sheet.size.0` long; or as long as what is held, if it was made smaller already.
    pub fn new(out: &'a mut Out<'b>, sheet: Sheet, paint: Paint, is_small: bool) -> Send<'a, 'b> {
        let clear = paint.is_clear();
        let row = sheet.held.0 as usize * bytes_of(clear);
        let most = ((MAX_PART - HEAD) / row).clamp(1, ROWS);
        let smaller = !is_small && sheet.held != sheet.size;
        Send {
            out,
            sheet,
            smaller: smaller.then(|| Smaller::new(sheet.size, sheet.held, clear)),
            paint,
            row: Vec::new(),
            strip: vec![0; HEAD],
            rows: 0,
            most,
            y: 0,
        }
    }

    /// The next one, as the decoder has it.
    pub fn row(&mut self, row: &[u8]) {
        let mut made = std::mem::take(&mut self.row);
        self.paint.row(row, &mut made);
        match self.smaller.take() {
            Some(mut smaller) => {
                smaller.add(&made, &mut |row| self.add(row));
                self.smaller = Some(smaller);
            }
            None => self.add(&made),
        }
        self.row = made;
    }

    fn add(&mut self, row: &[u8]) {
        if self.y + self.rows as u32 >= self.sheet.held.1 {
            return;
        }
        self.strip.extend(row);
        self.rows += 1;
        if self.rows == self.most {
            self.hand_over();
        }
    }

    /// How many rows were handed over is told as so many of the picture's own.
    fn hand_over(&mut self) {
        if self.rows == 0 {
            return;
        }
        let mut clear = self.paint.is_clear();
        // Much that could be seen through is not.
        if clear
            && self.strip[HEAD..]
                .as_chunks::<4>()
                .0
                .iter()
                .all(|d| d[3] == 255)
        {
            clear = false;
            let count = (self.strip.len() - HEAD) / 4;
            for n in 0..count {
                let from = HEAD + n * 4;
                self.strip.copy_within(from..from + 3, HEAD + n * 3);
            }
            self.strip.truncate(HEAD + count * 3);
        }
        part::begin(
            &mut self.strip,
            &self.sheet,
            self.y,
            self.rows as u32,
            clear,
        );
        self.y += self.rows as u32;
        let (whole, held) = (u64::from(self.sheet.size.1), u64::from(self.sheet.held.1));
        self.out
            .part(&self.strip, u64::from(self.y) * whole / held, Some(whole));
        self.strip.truncate(HEAD);
        self.rows = 0;
    }

    /// What is left, though it is not many. False if nothing at all was handed over.
    pub fn end(mut self) -> bool {
        self.hand_over();
        self.y > 0
    }
}

/// Makes fewer rows of those that come, each with fewer dots.
struct Smaller {
    clear: bool,
    across: Axis,
    down: Axis,
    /// The next row that comes, and the next that is made.
    from: u32,
    to: usize,
    sum: Vec<[f32; 4]>,
    row: Vec<u8>,
}

impl Smaller {
    fn new(from: (u32, u32), to: (u32, u32), clear: bool) -> Smaller {
        Smaller {
            clear,
            across: Axis::new(from.0, to.0, 0..to.0, false, false),
            down: Axis::new(from.1, to.1, 0..to.1, false, false),
            from: 0,
            to: 0,
            sum: vec![[0.0; 4]; to.0 as usize],
            row: Vec::new(),
        }
    }

    fn add(&mut self, row: &[u8], made: &mut dyn FnMut(&[u8])) {
        // One row may be in two of the new ones.
        while self.to < self.down.len() {
            let (first, shares) = self.down.at(self.to);
            let last = first + shares.len() as u32 - 1;
            if self.from < first {
                break;
            }
            if let Some(share) = shares.get((self.from - first) as usize) {
                self.across.add(row, self.clear, *share, &mut self.sum);
            }
            if self.from < last {
                break;
            }
            self.row.clear();
            let part = bytes_of(self.clear);
            for sum in &self.sum {
                self.row.extend(&dot(*sum)[..part]);
            }
            made(&self.row);
            self.sum.fill([0.0; 4]);
            self.to += 1;
        }
        self.from += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smaller_row_by_row_is_as_if_made_at_once() {
        let (from, to) = ((40_u32, 33_u32), (17_u32, 9_u32));
        let picture: Vec<u8> = (0..from.0 * from.1 * 3)
            .map(|n| (n * 7919 % 251) as u8)
            .collect();
        let mut smaller = Smaller::new(from, to, false);
        let mut rows = Vec::new();
        for row in picture.chunks(from.0 as usize * 3) {
            smaller.add(row, &mut |row| rows.push(row.to_vec()));
        }
        assert_eq!(rows.len(), to.1 as usize);
        let across = Axis::new(from.0, to.0, 0..to.0, false, false);
        let down = Axis::new(from.1, to.1, 0..to.1, false, false);
        for (y, row) in rows.iter().enumerate() {
            let mut sums = vec![[0.0; 4]; to.0 as usize];
            let (first, shares) = down.at(y);
            for (n, share) in shares.iter().enumerate() {
                let at = (first as usize + n) * from.0 as usize * 3;
                let line = &picture[at..at + from.0 as usize * 3];
                across.add(line, false, *share, &mut sums);
            }
            let once: Vec<u8> = sums.iter().flat_map(|s| dot(*s)[..3].to_vec()).collect();
            assert_eq!(*row, once, "{y}");
        }
    }
}

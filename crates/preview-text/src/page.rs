//! Which rows of a text are seen. Where it is moved to is only written down until it is drawn: before that nobody knows how
//! many rows a line has.

use std::collections::BTreeMap;

use crate::doc::Doc;
use crate::line::{Line, Pen, Room, Row};

/// What the rows are made of.
#[derive(Clone, Copy)]
pub(crate) struct On<'a> {
    pub doc: &'a Doc,
    pub pen: &'a dyn Pen,
    pub room: Room,
    /// Its lines all begin at the left.
    pub is_code: bool,
    /// How many rows there is room for.
    pub rows: f32,
}

/// A byte of a line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Place {
    pub line: usize,
    pub at: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum To {
    End,
    Place(Place),
}

/// A row, and how far down it begins, in rows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Seen {
    pub line: usize,
    pub n: usize,
    pub row: Row,
    pub y: f32,
}

#[derive(Debug, Default)]
pub(crate) struct Page {
    /// Those that are seen, and a few around.
    lines: BTreeMap<usize, Line>,
    /// The first that is seen, how much of its first row is not, and which row that is.
    top: Place,
    part: f32,
    row: usize,
    to: Option<To>,
    by: f32,
    room: Option<Room>,
    /// How far it is moved to the left, and how wide it was found to be, in units of the letters' size.
    pub left: f32,
    wide: f32,
    pub seen: Vec<Seen>,
}

/// Lines are kept so far around what is seen.
const AROUND: usize = 2;

impl Page {
    /// Another text comes, or the same one with more of it: what was measured is nothing any more.
    pub fn forget(&mut self) {
        self.lines.clear();
        self.room = None;
        self.wide = 0.0;
    }

    pub fn top(&self) -> Place {
        self.top
    }

    pub fn start(&mut self) {
        self.go(Place::default());
    }

    pub fn end(&mut self) {
        (self.to, self.by) = (Some(To::End), 0.0);
    }

    pub fn go(&mut self, place: Place) {
        (self.to, self.by) = (Some(To::Place(place)), 0.0);
    }

    /// Down by so many rows.
    pub fn by(&mut self, rows: f32) {
        self.by += rows;
    }

    pub fn aside(&mut self, by: f32) {
        self.left += by;
    }

    /// The line with this number, that there has to be.
    pub fn line(&mut self, on: &On, n: usize) -> &mut Line {
        let line = self.lines.entry(n).or_insert_with(|| {
            let (range, left) = on.doc.line(n);
            Line::new(range.clone(), left, on.doc.text(range), on.is_code)
        });
        line.fit(on.room);
        line
    }

    fn count(&mut self, on: &On, n: usize) -> usize {
        let line = self.line(on, n);
        line.count(on.doc.text(line.range.clone()), on.pen)
    }

    fn row(&mut self, on: &On, line: usize, n: usize) -> Option<Row> {
        let line = self.line(on, line);
        line.row(n, on.doc.text(line.range.clone()), on.pen)
    }

    fn row_of(&mut self, on: &On, place: Place) -> usize {
        let line = self.line(on, place.line);
        line.row_of(place.at, on.doc.text(line.range.clone()), on.pen)
    }

    /// Goes where it is to go, and finds what is seen there.
    pub fn settle(&mut self, on: &On) {
        self.seen.clear();
        let Some(last) = on.doc.lines().checked_sub(1) else {
            return;
        };
        if self.room.is_none_or(|room| room != on.room) {
            if self
                .room
                .is_some_and(|room| room.wide.is_some() != on.room.wide.is_some())
            {
                (self.left, self.wide) = (0.0, 0.0);
            }
            self.room = Some(on.room);
            // The rows are others, and the same text is to be seen.
            if self.to.is_none() && self.top.line <= last {
                self.row = self.row_of(on, self.top);
            } else {
                self.to.get_or_insert(To::End);
            }
        }
        match self.to.take() {
            Some(To::Place(place)) if place.line <= last => {
                self.top = place;
                self.row = self.row_of(on, place);
                self.part = 0.0;
            }
            Some(_) => self.last(on, last),
            None => {}
        }
        self.walk(on, last);
        if !self.look(on, last) && (self.top.line, self.row, self.part) != (0, 0, 0.0) {
            self.last(on, last);
            self.look(on, last);
        }
        let row = self.seen.first().map(|seen| seen.row.clone());
        let line = &self.lines[&self.top.line];
        // What is said of a line that is cut belongs to its last character.
        let at = row
            .and_then(|row| line.start(&row))
            .unwrap_or(line.range.len());
        self.top.at = at;
        self.look_aside(on);
        let from = self.top.line.saturating_sub(AROUND);
        let to = self.seen.last().map_or(from, |seen| seen.line) + AROUND;
        self.lines.retain(|n, _| (from..=to).contains(n));
    }

    /// Moves the top by as much as it is to be moved.
    fn walk(&mut self, on: &On, last: usize) {
        let mut part = self.part + std::mem::take(&mut self.by);
        while part >= 1.0 {
            if self.row(on, self.top.line, self.row + 1).is_some() {
                self.row += 1;
            } else if self.top.line < last {
                (self.top.line, self.row) = (self.top.line + 1, 0);
            } else {
                part = 0.0;
                break;
            }
            part -= 1.0;
        }
        while part < 0.0 {
            if self.row > 0 {
                self.row -= 1;
            } else if self.top.line > 0 {
                self.top.line -= 1;
                self.row = self.count(on, self.top.line) - 1;
            } else {
                part = 0.0;
                break;
            }
            part += 1.0;
        }
        self.part = part;
    }

    /// Has the last row be at the bottom.
    fn last(&mut self, on: &On, last: usize) {
        (self.top.line, self.part) = (last, 0.0);
        self.row = self.count(on, last) - 1;
        self.by = 1.0 - on.rows.max(1.0);
        self.walk(on, last);
    }

    /// Finds the rows there is room for. Whether there are enough.
    fn look(&mut self, on: &On, last: usize) -> bool {
        self.seen.clear();
        let (mut line, mut n, mut y) = (self.top.line, self.row, -self.part);
        // As much as comes of adding up is not missed.
        while y < on.rows - 0.01 {
            if let Some(row) = self.row(on, line, n) {
                self.seen.push(Seen { line, n, row, y });
                (n, y) = (n + 1, y + 1.0);
            } else if line < last {
                (line, n) = (line + 1, 0);
            } else {
                return false;
            }
        }
        true
    }

    /// Measures as much of the lines as is seen of them, when they are not broken up.
    fn look_aside(&mut self, on: &On) {
        if on.room.wide.is_some() {
            self.left = 0.0;
            return;
        }
        self.left = self.left.max(0.0);
        let to = self.left + on.room.seen;
        // There is always something to move on to, as long as not all of it is measured.
        let mut most = 0.0_f32;
        for n in 0..self.seen.len() {
            let line = self.line(on, self.seen[n].line);
            let more = line.reach(to, on.doc.text(line.range.clone()), on.pen);
            let (wide, cells) = (line.wide, line.cells.len());
            self.wide = self.wide.max(wide);
            most = most.max(if more { wide + on.room.seen } else { wide });
            if let Row::Cells(range) = &mut self.seen[n].row {
                range.end = cells;
            }
        }
        let most = most.max(self.wide) + on.room.digit;
        self.left = self.left.min((most - on.room.seen).max(0.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::line::tests::{room, Ruler};

    struct Test {
        doc: Doc,
        pen: Ruler,
        page: Page,
        wide: Option<f32>,
        rows: f32,
    }

    impl Test {
        fn new(text: &str, wide: Option<f32>, rows: f32) -> Test {
            Test {
                doc: Doc::new(text.into()),
                pen: Ruler::default(),
                page: Page::default(),
                wide,
                rows,
            }
        }

        /// The line, the row in it, and how far down it is.
        fn seen(&mut self) -> Vec<(usize, usize, f32)> {
            self.page.settle(&On {
                doc: &self.doc,
                pen: &self.pen,
                room: room(self.wide),
                is_code: true,
                rows: self.rows,
            });
            let seen = self.page.seen.iter();
            seen.map(|seen| (seen.line, seen.n, seen.y)).collect()
        }

        #[track_caller]
        fn at(&mut self, line: usize, row: usize, y: f32) {
            assert_eq!(self.seen()[0], (line, row, y));
        }
    }

    #[test]
    fn it_is_moved_by_rows_and_not_past_its_ends() {
        // Two rows each.
        let mut test = Test::new(&"abcd\n".repeat(100), Some(1.0), 4.5);
        let first = test.seen();
        assert_eq!(first.len(), 5);
        assert_eq!((first[0], first[4]), ((0, 0, 0.0), (2, 0, 4.0)));
        test.page.by(3.0);
        test.at(1, 1, 0.0);
        test.page.by(0.25);
        test.at(1, 1, -0.25);
        test.page.by(-1.25);
        test.at(1, 0, 0.0);
        test.page.by(-9.0);
        test.at(0, 0, 0.0);
        test.page.by(-1.0);
        test.at(0, 0, 0.0);
        test.page.end();
        let last = test.seen();
        assert_eq!(*last.last().unwrap(), (99, 1, 3.5));
        assert_eq!(last[0], (97, 1, -0.5));
        for by in [0.1, 1.0, 1e4] {
            test.page.by(by);
            assert_eq!(test.seen(), last);
        }
        test.page.by(-0.5);
        test.at(97, 1, 0.0);
        test.page.start();
        test.at(0, 0, 0.0);
    }

    #[test]
    fn what_is_short_stays_at_the_top() {
        let mut test = Test::new("a\nb", Some(9.0), 5.0);
        test.page.end();
        test.page.by(3.0);
        assert_eq!(test.seen(), [(0, 0, 0.0), (1, 0, 1.0)]);
        assert!(Test::new("", None, 5.0).seen().is_empty());
    }

    #[test]
    fn the_same_text_is_seen_when_the_rows_are_others() {
        let text = format!("{}\n", "abcdefgh ".repeat(10)).repeat(50);
        let mut test = Test::new(&text, Some(4.5), 6.0);
        test.page.by(37.0);
        test.at(3, 7, 0.0);
        assert_eq!(test.page.top(), Place { line: 3, at: 63 });
        test.wide = Some(9.0);
        test.at(3, 3, 0.0);
        test.wide = None;
        test.at(3, 0, 0.0);
        test.wide = Some(4.5);
        test.at(3, 0, 0.0);
    }

    #[test]
    fn a_line_that_is_gone_is_the_last_one() {
        let mut test = Test::new(&"a\n".repeat(2_000), None, 10.0);
        test.page.go(Place { line: 1_500, at: 0 });
        test.at(1_500, 0, 0.0);
        test.doc = Doc::new("a\n".repeat(100));
        test.page.forget();
        test.at(90, 0, 0.0);
        // More of it changes nothing.
        test.page.by(-0.5);
        test.at(89, 0, -0.5);
        test.doc = Doc::new("a\n".repeat(200));
        test.page.forget();
        test.at(89, 0, -0.5);
    }

    #[test]
    fn it_goes_aside_as_far_as_there_is_text() {
        let long = "ab ".repeat(2_000);
        let mut test = Test::new(&format!("{long}\nb\n"), None, 5.0);
        test.page.aside(-5.0);
        test.seen();
        assert_eq!(test.page.left, 0.0);
        assert!(test.pen.measured.get() < 1_100);
        test.page.aside(100.0);
        test.seen();
        assert_eq!(test.page.left, 100.0);
        // Each time there is something more, until there is none.
        for _ in 0..20 {
            test.page.aside(1e4);
            test.seen();
        }
        assert_eq!(test.page.left, 3_000.0 + 0.5 - 10.0);
        test.wide = Some(10.0);
        test.seen();
        assert_eq!(test.page.left, 0.0);
        // What is measured last may be less than what is seen.
        let mut test = Test::new(&"a".repeat(501), None, 5.0);
        for _ in 0..3 {
            test.page.aside(1e4);
            test.seen();
        }
        assert_eq!(test.page.left, 250.5 + 0.5 - 10.0);
    }

    /// Whatever is seen, only what is around it is kept.
    #[test]
    fn little_is_kept() {
        let mut test = Test::new(&"\n".repeat(1 << 20), Some(9.0), 40.0);
        for _ in 0..50 {
            test.page.by(39.0);
            test.seen();
        }
        test.page.end();
        test.at((1 << 20) - 40, 0, 0.0);
        assert!(test.page.lines.len() <= 44);
    }
}

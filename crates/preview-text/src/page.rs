//! Which rows of a text are seen. Where it is moved to is only written down until it is drawn: before that nobody knows how
//! many rows a line has.

use std::collections::BTreeMap;
use std::ops::Range;

use crate::doc::{Doc, Place};
use crate::line::{Line, Near, Pen, Room, Row};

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

    /// The first that is seen, or will be once it is drawn.
    pub fn top(&self) -> Place {
        match self.to {
            Some(To::Place(place)) => place,
            _ => self.top,
        }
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

    /// Has the line measured up to that place, and says in which of its rows that is and how far from its left edge.
    fn at(&mut self, on: &On, place: Place) -> (usize, f32) {
        let line = self.line(on, place.line);
        let text = on.doc.text(line.range.clone());
        line.reach_at(place.at, text, on.pen);
        let n = line.row_of(place.at, text, on.pen);
        let row = line.row(n, text, on.pen);
        (n, row.map_or(0.0, |row| line.x_of(&row, place.at)))
    }

    fn near(&mut self, on: &On, at: (usize, usize), x: f32, near: Near) -> Place {
        let (n, row) = at;
        let line = self.line(on, n);
        let text = on.doc.text(line.range.clone());
        line.reach(x + 1.0, text, on.pen);
        let is_last = !matches!(
            line.row(row + 1, text, on.pen),
            Some(Row::Cells(_) | Row::Of(_))
        );
        let near = match near {
            // Nothing begins there.
            Near::Within if is_last => Near::Edge,
            near => near,
        };
        let at = match line.row(row, text, on.pen) {
            Some(row) => line.at_x(&row, x, near),
            None => 0,
        };
        Place { line: n, at }
    }

    /// What is seen at that place: rows down from the top, and as far from the left edge of the text.
    pub fn hit(&mut self, on: &On, (x, y): (f32, f32), near: Near) -> Place {
        let all = self.seen.iter();
        let Some(seen) = all.rev().find(|seen| seen.y <= y).or(self.seen.first()) else {
            return Place::default();
        };
        let (line, n, seen_y) = (seen.line, seen.n, seen.y);
        // There may be more rows of the last line than are seen.
        let is_last = line + 1 == on.doc.lines()
            && !matches!(self.row(on, line, n + 1), Some(Row::Cells(_) | Row::Of(_)));
        if y >= seen_y + 1.0 && is_last {
            // Below the end of it.
            let at = on.doc.line(line).0.len();
            return Place { line, at };
        }
        self.near(on, (line, n), x + self.left, near)
    }

    /// So many rows further on, or back, as near as there is something to `x`, or to where it is now. And where that is.
    pub fn step(&mut self, on: &On, from: Place, rows: isize, x: Option<f32>) -> (Place, f32) {
        let (mut row, at) = self.at(on, from);
        let x = x.unwrap_or(at);
        let mut line = from.line;
        let is_text = |row: Option<Row>| matches!(row, Some(Row::Cells(_) | Row::Of(_)));
        for _ in 0..rows.unsigned_abs() {
            if rows > 0 {
                if is_text(self.row(on, line, row + 1)) {
                    row += 1;
                } else if line + 1 < on.doc.lines() {
                    (line, row) = (line + 1, 0);
                } else {
                    let at = on.doc.line(line).0.len();
                    return (Place { line, at }, x);
                }
            } else if row > 0 {
                row -= 1;
            } else if line > 0 {
                line -= 1;
                row = self.count(on, line) - 1;
                row -= usize::from(row > 0 && !is_text(self.row(on, line, row)));
            } else {
                return (Place::default(), x);
            }
        }
        (self.near(on, (line, row), x, Near::Within), x)
    }

    /// Goes there if it is not seen: only as far as it has to, or to have it in the middle.
    pub fn reveal(&mut self, on: &On, place: Place, middle: bool) {
        let (n, x) = self.at(on, place);
        let is_it = |seen: &&Seen| (seen.line, seen.n) == (place.line, n);
        let seen = self.seen.iter().find(is_it);
        if !seen.is_some_and(|seen| seen.y > -0.01 && seen.y + 1.0 <= on.rows + 0.01) {
            let is_above = (place.line, n) <= (self.top.line, self.row);
            self.go(place);
            let rows = on.rows.floor();
            self.by(if middle {
                -(rows / 3.0).floor()
            } else if is_above {
                0.0
            } else {
                1.0 - on.rows
            });
        }
        self.reveal_aside(on, x);
    }

    /// Has that row be the first that is seen, or the last.
    pub fn put(&mut self, on: &On, place: Place, top: bool) {
        let (_, x) = self.at(on, place);
        self.go(place);
        if !top {
            self.by(1.0 - on.rows);
        }
        self.reveal_aside(on, x);
    }

    /// Where that part of the text is seen, row by row: how far from its left edge, how many rows down, and how wide.
    pub fn areas(&mut self, on: &On, part: &Range<usize>) -> Vec<(f32, f32, f32)> {
        let seen = std::mem::take(&mut self.seen);
        let left = self.left;
        let mut all = Vec::new();
        for row in &seen {
            let line = self.line(on, row.line);
            let of = line.of_row(&row.row);
            let start = line.range.start;
            let within = part.start.max(start + of.start)..part.end.min(start + of.end);
            if within.start < within.end {
                let within = within.start - start..within.end - start;
                let areas = line.areas(&row.row, &[within]).into_iter();
                all.extend(areas.map(|(_, x, wide)| (x - left, row.y, wide)));
            }
            // The end of a line has no width, but something of it is to be seen.
            let end = line.range.end;
            let is_end = matches!(row.row, Row::Cells(_)) && start + of.end == end;
            if is_end && part.start <= end && end < part.end {
                let x = line.x_of(&row.row, of.end);
                all.push((x - left, row.y, on.room.digit));
            }
        }
        self.seen = seen;
        all
    }

    fn reveal_aside(&mut self, on: &On, x: f32) {
        if on.room.wide.is_none() {
            let (from, seen) = (self.left, on.room.seen);
            let edge = (seen / 4.0).min(4.0);
            if x < from {
                self.left = (x - edge).max(0.0);
            } else if x > from + seen - edge {
                self.left = x - seen + 2.0 * edge;
            }
        }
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

        fn with<T>(&mut self, how: impl FnOnce(&mut Page, &On) -> T) -> T {
            let on = On {
                doc: &self.doc,
                pen: &self.pen,
                room: room(self.wide),
                is_code: true,
                rows: self.rows,
            };
            self.page.settle(&on);
            how(&mut self.page, &on)
        }

        /// The line, the row in it, and how far down it is.
        fn seen(&mut self) -> Vec<(usize, usize, f32)> {
            self.with(|_, _| {});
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
        let place = Place { line: 1, at: 0 };
        test.page.go(place);
        assert_eq!(test.page.top(), place, "before it is drawn there");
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

    fn place(line: usize, at: usize) -> Place {
        Place { line, at }
    }

    #[test]
    fn what_is_under_the_mouse_is_found() {
        // `abc`, `def`, and then `gh`.
        let mut test = Test::new("abcdefgh\nij\n", Some(1.5), 9.0);
        let mut hit = |x, y, near| test.with(|page, on| page.hit(on, (x, y), near));
        assert_eq!(hit(0.6, 0.5, Near::Edge), place(0, 1));
        assert_eq!(hit(0.9, 0.5, Near::Edge), place(0, 2));
        assert_eq!(hit(0.9, 0.5, Near::Under), place(0, 1));
        assert_eq!(hit(9.0, 0.5, Near::Edge), place(0, 3));
        assert_eq!(hit(-3.0, 1.0, Near::Edge), place(0, 3));
        assert_eq!(hit(9.0, 2.5, Near::Edge), place(0, 8));
        assert_eq!(hit(0.0, -5.0, Near::Edge), place(0, 0));
        assert_eq!(hit(0.6, 3.5, Near::Edge), place(1, 1));
        // Below all of it, unless there are more rows of it.
        assert_eq!(hit(0.0, 7.0, Near::Edge), place(1, 2));
        assert_eq!(
            Test::new("", None, 5.0).with(|page, on| page.hit(on, (1.0, 1.0), Near::Edge)),
            place(0, 0)
        );
        let mut test = Test::new("abcdefghi", Some(1.5), 2.0);
        let hit = test.with(|page, on| page.hit(on, (0.0, 9.0), Near::Edge));
        assert_eq!(hit, place(0, 3));
        // Moved to the left.
        let mut test = Test::new(&"ab".repeat(99), None, 5.0);
        test.page.aside(20.0);
        let hit = test.with(|page, on| page.hit(on, (1.1, 0.0), Near::Edge));
        assert_eq!(hit, place(0, 42));
    }

    #[test]
    fn a_part_is_where_its_letters_are() {
        let mut test = Test::new("abcdef\n\ngh\n", Some(1.5), 9.0);
        let mut areas = |part| test.with(|page, on| page.areas(on, &part));
        assert_eq!(areas(1..5), [(0.5, 0.0, 1.0), (0.0, 1.0, 1.0)]);
        assert_eq!(areas(5..6), [(1.0, 1.0, 0.5)]);
        // An empty line has no letters, and is somewhere.
        assert_eq!(areas(7..8), [(0.0, 2.0, 0.5)]);
        assert_eq!(areas(2..2), []);
        let mut test = Test::new(&"ab".repeat(99), None, 5.0);
        test.page.aside(20.0);
        let areas = test.with(|page, on| page.areas(on, &(42..44)));
        assert_eq!(areas, [(1.0, 0.0, 1.0)]);
    }

    #[test]
    fn a_row_is_put_at_an_edge() {
        let mut test = Test::new(&"ab\n".repeat(100), Some(9.0), 5.0);
        for (line, top, first) in [
            (50, true, 50),
            (50, false, 46),
            (51, true, 51),
            (99, true, 95),
        ] {
            test.with(|page, on| page.put(on, place(line, 1), top));
            test.at(first, 0, 0.0);
        }
    }

    #[test]
    fn a_step_goes_to_the_nearest_of_the_next_row() {
        let mut test = Test::new("abcdefgh\n\nijklm", Some(1.5), 9.0);
        let mut step = |from, rows, x| test.with(|page, on| page.step(on, from, rows, x));
        assert_eq!(step(place(0, 2), 1, None), (place(0, 5), 1.0));
        assert_eq!(step(place(0, 5), 1, Some(1.0)), (place(0, 8), 1.0));
        assert_eq!(step(place(0, 8), 1, Some(1.0)), (place(1, 0), 1.0));
        assert_eq!(step(place(1, 0), 1, Some(1.0)), (place(2, 2), 1.0));
        assert_eq!(step(place(2, 2), 9, Some(1.0)), (place(2, 5), 1.0));
        assert_eq!(step(place(2, 2), -2, Some(1.0)), (place(0, 8), 1.0));
        assert_eq!(step(place(2, 2), -99, Some(1.0)), (place(0, 0), 1.0));
        // Its end is where the next row begins, so it stays before that.
        assert_eq!(step(place(0, 8), -1, Some(9.0)), (place(0, 5), 9.0));
        // What says how much is not shown is nowhere to go.
        let long = "a".repeat(crate::doc::LONGEST);
        let mut test = Test::new(&format!("b\n{long}aa\nc"), None, 9.0);
        let mut step = |from, rows| test.with(|page, on| page.step(on, from, rows, None).0);
        assert_eq!(step(place(1, 1), 1), place(2, 1));
        assert_eq!(step(place(2, 1), -1), place(1, 1));
    }

    #[test]
    fn what_is_looked_for_comes_to_be_seen() {
        let mut test = Test::new(&"abcd\n".repeat(100), Some(1.0), 4.5);
        let mut see = |line, middle| {
            test.with(|page, on| page.reveal(on, place(line, 2), middle));
            let seen = test.seen();
            let is_seen =
                |(l, n, y): &(_, _, f32)| (*l, *n) == (line, 1) && *y >= -0.01 && y + 1.0 <= 4.51;
            assert!(seen.iter().any(is_seen), "{line} in {seen:?}");
            seen[0]
        };
        assert_eq!(see(1, true), (0, 0, 0.0));
        assert_eq!(see(50, true), (50, 0, 0.0));
        assert_eq!(see(51, false), (50, 0, 0.0));
        assert_eq!(see(52, false), (50, 1, -0.5));
        assert_eq!(see(20, false), (20, 1, 0.0));
        assert_eq!(see(99, true), (97, 1, -0.5));
        assert_eq!(see(0, true), (0, 0, 0.0));
        // To the side as well, and back.
        let mut test = Test::new(&"ab ".repeat(900), None, 4.0);
        for at in [1_500, 30, 2_699, 0] {
            test.with(|page, on| page.reveal(on, place(0, at), false));
            test.seen();
            let from = test.page.left;
            assert!(
                (from..from + 10.0).contains(&(at as f32 / 2.0)),
                "{at} {from}"
            );
        }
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

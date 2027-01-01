//! One line of the text, as rows on the screen. It is measured from its beginning only as far as it is seen: a line may be as
//! long as the file.

use std::ops::Range;

use lang::trf;
use preview_window::{Cluster, Code, Laid};

use crate::character::{begins_right, is_from_right, show, Characters};
use crate::lex::{Class, Span};

/// Measures in units, for letters of one unit. Windows does, but for the tests.
pub(crate) trait Pen {
    fn clusters(&self, text: &str) -> Vec<Cluster>;
    /// Windows' own rows of a text that goes from the right: how many bytes are in each, and how wide the widest is.
    fn lay(&self, code: &Code) -> preview_window::Rows;
}

/// So many characters are measured at a time. Windows takes far more than twice as long for twice as many.
const PIECE: usize = 500;
/// So many of the next are looked at to know whether a row may end there.
const AHEAD: usize = 16;
/// Between where a tab may end, in digits.
const TAB: f32 = 4.0;

/// How the rows are to be. In units of the letters' size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Room {
    /// None if a line is one row.
    pub wide: Option<f32>,
    /// How wide a digit is.
    pub digit: f32,
    /// How much is seen.
    pub seen: f32,
    /// How large the letters are and how high a row is, in units. What Windows laid out is only right for one size.
    pub size: (f32, f32),
}

/// Which place in a row is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Near {
    /// The nearest between two characters, or at the ends.
    Edge,
    /// The same but for the end of the row, which is where the next one begins.
    Within,
    /// Where the character begins that is there.
    Under,
}

/// One of the characters, or what is seen in its place.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cell {
    /// Where it ends in the text of the file, from the beginning of the line, and in what is shown.
    pub end: u32,
    pub shown: u32,
    /// None for a tab: that depends on where it is.
    wide: Option<f32>,
    breaks: bool,
    blank: bool,
    /// It is not what is in the file.
    pub written: bool,
}

/// Cells of a line.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Row {
    Cells(Range<usize>),
    /// The one with this number in what Windows laid out.
    Of(usize),
    /// How many characters are not shown.
    Left(usize),
}

#[derive(Debug)]
pub(crate) struct Line {
    /// Where it is in the text.
    pub range: Range<usize>,
    left: usize,
    pub shown: String,
    pub cells: Vec<Cell>,
    /// Some of it goes from the right, and whether all of it begins there.
    pub right: Option<bool>,
    /// What Windows made of it then, and what of it is in each row.
    pub laid: Option<Laid>,
    within: Vec<Range<usize>>,
    room: Option<Room>,
    rows: Vec<Row>,
    /// Of the row that is not full yet: where it begins, how wide it is, where it may end, and which cell is next.
    open: (usize, f32, usize, usize),
    /// How wide the widest row is, as far as that is known.
    pub wide: f32,
    is_done: bool,
}

impl Line {
    /// `is_code`: whatever is in it, it begins at the left.
    pub fn new(range: Range<usize>, left: usize, text: &str, is_code: bool) -> Line {
        let right = text.chars().any(is_from_right);
        Line {
            range,
            left,
            shown: String::new(),
            cells: Vec::new(),
            right: right.then(|| !is_code && begins_right(text)),
            laid: None,
            within: Vec::new(),
            room: None,
            rows: Vec::new(),
            open: (0, 0.0, 0, 0),
            wide: 0.0,
            is_done: false,
        }
    }

    /// Whether every cell is there.
    fn is_whole(&self) -> bool {
        self.end() == self.range.len()
    }

    /// Up to where there are cells.
    fn end(&self) -> usize {
        self.cells.last().map_or(0, |c| c.end as usize)
    }

    /// The next cells, of `text`, which is the whole line. Not measured if there is no `pen`.
    fn grow(&mut self, text: &str, pen: Option<&dyn Pen>) {
        let first = self.cells.len();
        let (from, mut end) = (self.shown.len(), self.end());
        let mut characters = Characters(&text[end..]);
        for one in characters.by_ref().take(PIECE) {
            let written = show(one, &mut self.shown);
            end += one.len();
            self.cells.push(Cell {
                end: end as u32,
                shown: self.shown.len() as u32,
                wide: (one != "\t").then_some(0.0),
                breaks: false,
                blank: one == "\t",
                written,
            });
        }
        let Some(pen) = pen else {
            return;
        };
        let mut piece = self.shown[from..].replace('\t', " ");
        for one in characters.take(AHEAD) {
            show(if one == "\t" { " " } else { one }, &mut piece);
        }
        let mut at = from;
        let mut n = first;
        for cluster in pen.clusters(&piece) {
            // Of one that is several characters, the first gets all of it.
            while self.cells.get(n).is_some_and(|c| c.shown as usize <= at) {
                n += 1;
            }
            let Some(cell) = self.cells.get_mut(n) else {
                break;
            };
            at += cluster.long;
            if let Some(wide) = &mut cell.wide {
                *wide += cluster.wide;
                cell.blank = cluster.blank;
            }
            // Of several that are one character, the last says it.
            cell.breaks = cluster.breaks && at >= cell.shown as usize;
        }
    }

    /// Makes the rows anew if they are to be otherwise than they were.
    pub fn fit(&mut self, room: Room) {
        let is_same = self.room.is_some_and(|had| {
            let seen = self.right.is_none() || (had.seen, had.size) == (room.seen, room.size);
            had.wide == room.wide && had.digit == room.digit && seen
        });
        if !is_same {
            self.room = Some(room);
            self.rows.clear();
            self.laid = None;
            self.within.clear();
            self.open = (0, 0.0, 0, 0);
            self.wide = 0.0;
            self.is_done = false;
        }
    }

    /// It is one row, however long it gets, and only as much of it is measured as is seen.
    fn is_one(&self) -> bool {
        self.right.is_none() && self.room.is_some_and(|room| room.wide.is_none())
    }

    /// The row with this number, if there are so many.
    pub fn row(&mut self, n: usize, text: &str, pen: &dyn Pen) -> Option<Row> {
        if self.is_one() {
            return match n {
                0 => Some(Row::Cells(0..self.cells.len())),
                1 if self.left > 0 => Some(Row::Left(self.left)),
                _ => None,
            };
        }
        while self.rows.len() <= n && !self.is_done {
            self.go_on(text, pen);
        }
        self.rows.get(n).cloned()
    }

    /// The first row, if it was measured.
    pub fn first(&self) -> Option<Row> {
        if self.is_one() {
            return Some(Row::Cells(0..self.cells.len()));
        }
        self.rows.first().cloned()
    }

    pub fn count(&mut self, text: &str, pen: &dyn Pen) -> usize {
        if self.is_one() {
            return 1 + usize::from(self.left > 0);
        }
        while !self.is_done {
            self.go_on(text, pen);
        }
        self.rows.len()
    }

    /// Which row that byte of the line is in.
    pub fn row_of(&mut self, at: usize, text: &str, pen: &dyn Pen) -> usize {
        let mut n = 0;
        while self.row(n + 1, text, pen).is_some_and(|row| {
            let start = self.start(&row);
            start.is_some_and(|start| start <= at)
        }) {
            n += 1;
        }
        n
    }

    /// Where a row begins in the line, unless it is none of its text.
    pub fn start(&self, row: &Row) -> Option<usize> {
        (!matches!(row, Row::Left(_))).then(|| self.of_row(row).start)
    }

    /// Has everything up to that byte measured.
    pub fn reach_at(&mut self, at: usize, text: &str, pen: &dyn Pen) {
        while !self.is_done && self.end() <= at {
            self.go_on(text, pen);
        }
    }

    /// The cell that begins there, or has that byte in it. One more than there are at the end.
    pub fn cell_of(&self, at: usize) -> usize {
        self.cells.partition_point(|c| c.end as usize <= at)
    }

    /// Where that one begins.
    fn begin(&self, cell: usize) -> usize {
        cell.checked_sub(1)
            .map_or(0, |n| self.cells[n].end as usize)
    }

    /// How far from the left edge of the row that byte is seen.
    pub fn x_of(&self, row: &Row, at: usize) -> f32 {
        let cell = self.cell_of(at);
        match row {
            Row::Cells(cells) => {
                let cells = cells.start..cell.clamp(cells.start, cells.end);
                cells.fold(0.0, |x, n| x + self.width(n, x))
            }
            Row::Of(_) => self.laid.as_ref().map_or(0.0, |laid| {
                laid.place(&self.shown, self.places(&(0..cell)).end).0 / self.size().0
            }),
            Row::Left(_) => 0.0,
        }
    }

    fn size(&self) -> (f32, f32) {
        self.room.map_or((1.0, 1.0), |room| room.size)
    }

    pub fn at_x(&self, row: &Row, x: f32, near: Near) -> usize {
        let is_under = near == Near::Under;
        let (cell, cells) = match row {
            Row::Cells(cells) => {
                let mut left = 0.0;
                let is_left = |n: &usize| {
                    let wide = self.width(*n, left);
                    left += wide;
                    x < if is_under { left } else { left - wide / 2.0 }
                };
                (
                    cells.clone().find(is_left).unwrap_or(cells.end),
                    cells.clone(),
                )
            }
            Row::Of(n) => {
                let (size, high) = self.size();
                let within = &self.within[*n];
                let hit = self.laid.as_ref().map_or(within.start, |laid| {
                    laid.at(&self.shown, (x * size, (*n as f32 + 0.5) * high), is_under)
                });
                let cell = |at: usize| self.cells.partition_point(|c| c.shown as usize <= at);
                let cells = cell(within.start)..cell(within.end);
                (cell(hit).clamp(cells.start, cells.end), cells)
            }
            Row::Left(_) => return self.range.len(),
        };
        let last = cells.end - usize::from(near != Near::Edge && !cells.is_empty());
        self.begin(cell.min(last.max(cells.start)))
    }

    /// Where these are in the row, from its left edge: the number of each, how far it is and how wide. They come one after
    /// another.
    pub fn areas(&self, row: &Row, parts: &[Range<usize>]) -> Vec<(usize, f32, f32)> {
        let mut all = Vec::new();
        match row {
            Row::Cells(cells) => {
                let (mut n, mut x) = (cells.start, 0.0);
                for (part, range) in parts.iter().enumerate() {
                    let end = self.cell_of(range.end).min(cells.end);
                    let start = self.cell_of(range.start);
                    while n < start.min(end) {
                        x += self.width(n, x);
                        n += 1;
                    }
                    let left = x;
                    while n < end {
                        x += self.width(n, x);
                        n += 1;
                    }
                    if x > left {
                        all.push((part, left, x - left));
                    }
                }
            }
            Row::Of(n) => {
                let (within, (size, high)) = (&self.within[*n], self.size());
                let shown = |range: &Range<usize>| {
                    let cells = self.cell_of(range.start)..self.cell_of(range.end);
                    let shown = self.places(&cells);
                    let start = shown.start.max(within.start);
                    start..shown.end.min(within.end).max(start)
                };
                let shown: Vec<_> = parts.iter().map(shown).collect();
                if let Some(laid) = &self.laid {
                    // One that ends with the row may be said to be in the next one as well.
                    let top = *n as f32 * high;
                    let pieces = laid.areas(&self.shown, &shown).into_iter();
                    let here = pieces.filter(|p| (p.area.y - top).abs() < high / 2.0);
                    all.extend(here.map(|p| (p.part, p.area.x / size, p.area.w / size)));
                }
            }
            Row::Left(_) => {}
        }
        all
    }

    /// How many bytes of the line are in the row.
    pub fn of_row(&self, row: &Row) -> Range<usize> {
        match row {
            Row::Cells(cells) => self.begin(cells.start)..self.begin(cells.end),
            Row::Of(n) => {
                let within = &self.within[*n];
                let cell = |at: usize| self.cells.partition_point(|c| c.shown as usize <= at);
                self.begin(cell(within.start))..self.begin(cell(within.end))
            }
            Row::Left(_) => self.range.len()..self.range.len(),
        }
    }

    /// What is seen in a row.
    pub fn says(&self, row: &Row) -> String {
        match row {
            Row::Cells(cells) => self.shown[self.places(cells)].into(),
            Row::Of(n) => self.shown[self.within[*n].clone()].into(),
            Row::Left(left) => trf!(
                zh: ("…还有 {left} 个字符没有显示"),
                en: ("… {} not shown", lang::count(*left, "character", "characters")),
            ),
        }
    }

    /// Where these are in what is shown.
    pub fn places(&self, cells: &Range<usize>) -> Range<usize> {
        let end = |n: usize| n.checked_sub(1).map_or(0, |n| self.cells[n].shown as usize);
        end(cells.start)..end(cells.end)
    }

    pub fn is_tab(&self, cell: usize) -> bool {
        self.cells[cell].wide.is_none()
    }

    /// How wide that cell is when it begins there.
    pub fn width(&self, cell: usize, at: f32) -> f32 {
        self.cells[cell].wide.unwrap_or_else(|| {
            let tab = TAB * self.room.map_or(1.0, |room| room.digit).max(0.1);
            ((at / tab + 0.01).floor() + 1.0) * tab - at
        })
    }

    /// Of a line that is one row: measures on until it is as wide as that. Whether there is more of it.
    pub fn reach(&mut self, wide: f32, text: &str, pen: &dyn Pen) -> bool {
        while !self.is_done && self.wide < wide {
            self.go_on(text, pen);
        }
        !self.is_done
    }

    /// What there is of `spans` in these cells, in what is shown, and what is written out as `signs`. `over` goes over both:
    /// parts of the text one after another, that begin and end with characters.
    pub fn colours<C: Copy + PartialEq>(
        &self,
        cells: Range<usize>,
        spans: &[Span],
        colour: impl Fn(Class) -> C,
        signs: C,
        over: &[(Range<usize>, C)],
    ) -> Vec<(Range<usize>, C)> {
        let mut all: Vec<(Range<usize>, C)> = Vec::new();
        let mut over = over.iter().peekable();
        let mut spans = spans.iter().peekable();
        for n in cells {
            let at = self.places(&(n..n + 1));
            let start = self.range.start + self.begin(n);
            while spans.next_if(|span| span.end as usize <= start).is_some() {}
            let span = spans.peek().filter(|span| span.start as usize <= start);
            while over.next_if(|(range, _)| range.end <= start).is_some() {}
            let over = over.peek().filter(|(range, _)| range.start <= start);
            let with = match span {
                _ if over.is_some() => over.map_or(signs, |(_, colour)| *colour),
                _ if self.cells[n].written => signs,
                Some(span) => colour(span.class),
                None => continue,
            };
            match all.last_mut() {
                Some((range, last)) if *last == with && range.end == at.start => range.end = at.end,
                _ => all.push((at, with)),
            }
        }
        all
    }

    /// Finds at least one more row, or that there is none, or measures some more.
    fn go_on(&mut self, text: &str, pen: &dyn Pen) {
        let Some(room) = self.room else {
            self.is_done = true;
            return;
        };
        if let Some(from_right) = self.right {
            self.lay_out(room, from_right, text, pen);
        } else {
            self.break_up(room, text, pen);
        }
    }

    fn end_rows(&mut self) {
        if self.left > 0 {
            self.rows.push(Row::Left(self.left));
        }
        self.is_done = true;
    }

    fn break_up(&mut self, room: Room, text: &str, pen: &dyn Pen) {
        let (mut start, mut x, mut may, mut next) = self.open;
        if next == self.cells.len() && !self.is_whole() {
            self.grow(text, Some(pen));
        }
        while let Some(cell) = self.cells.get(next) {
            let wide = self.width(next, x);
            let is_over = room.wide.is_some_and(|room| x + wide > room);
            if is_over && next > start && !cell.blank {
                let end = if may > start { may } else { next };
                self.rows.push(Row::Cells(start..end));
                (start, x, may, next) = (end, 0.0, end, end);
                continue;
            }
            x += wide;
            next += 1;
            if cell.breaks || cell.wide.is_none() {
                may = next;
            }
            self.wide = self.wide.max(x);
        }
        self.open = (start, x, may, next);
        if self.is_whole() {
            self.rows.push(Row::Cells(start..next));
            self.end_rows();
        }
    }

    /// Has Windows lay out all of it: where letters go from the right, none can be placed without the others.
    fn lay_out(&mut self, room: Room, from_right: bool, text: &str, pen: &dyn Pen) {
        while !self.is_whole() {
            self.grow(text, None);
        }
        let laid = pen.lay(&Code {
            text: &self.shown,
            size: 1.0,
            high: 1.0,
            room: room.seen,
            wraps: room.wide.is_some(),
            tab: TAB * room.digit,
            from_right,
        });
        self.wide = laid.wide;
        let mut at = 0;
        self.within.extend(laid.long.iter().map(|long| {
            let start = at;
            at = (at + long).min(self.shown.len());
            start..at
        }));
        if self.within.is_empty() {
            self.within.push(0..self.shown.len());
        }
        self.rows.extend((0..self.within.len()).map(Row::Of));
        self.laid = laid.laid;
        self.end_rows();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::Cell as Count;

    use super::*;

    /// A letter is half as wide as it is high, and what is not ASCII as wide.
    #[derive(Default)]
    pub struct Ruler {
        /// How many characters were measured.
        pub measured: Count<usize>,
    }

    impl Pen for Ruler {
        fn clusters(&self, text: &str) -> Vec<Cluster> {
            self.measured.set(self.measured.get() + text.len());
            let one = |c: char| Cluster {
                long: c.len_utf8(),
                wide: if c.is_ascii() { 0.5 } else { 1.0 },
                breaks: c == ' ' || !c.is_ascii(),
                blank: c == ' ',
            };
            text.chars().map(one).collect()
        }

        fn lay(&self, code: &Code) -> preview_window::Rows {
            let long: Vec<_> = code.text.chars().map(char::len_utf8).collect();
            let most = if code.wraps {
                code.room as usize
            } else {
                usize::MAX
            };
            preview_window::Rows {
                long: long.chunks(most).map(|row| row.iter().sum()).collect(),
                wide: long.len().min(most) as f32,
                laid: None,
            }
        }
    }

    pub fn room(wide: Option<f32>) -> Room {
        Room {
            wide,
            digit: 0.5,
            seen: wide.unwrap_or(10.0),
            size: (1.0, 1.0),
        }
    }

    fn line(text: &str, wide: Option<f32>) -> Line {
        let mut line = Line::new(0..text.len(), 0, text, true);
        line.fit(room(wide));
        line
    }

    fn rows(text: &str, wide: f32) -> Vec<String> {
        let mut line = line(text, Some(wide));
        let count = line.count(text, &Ruler::default());
        let mut starts = Vec::new();
        let rows = (0..count).map(|n| {
            let row = line.row(n, text, &Ruler::default()).unwrap();
            starts.extend(line.start(&row));
            line.says(&row)
        });
        let rows: Vec<_> = rows.collect();
        for (n, start) in starts.into_iter().enumerate() {
            assert_eq!(line.row_of(start, text, &Ruler::default()), n);
        }
        rows
    }

    #[test]
    fn a_line_is_broken_where_words_end() {
        assert_eq!(rows("ab cd ef", 3.0), ["ab cd ", "ef"]);
        assert_eq!(rows("ab cd ef", 2.5), ["ab cd ", "ef"]);
        assert_eq!(rows("ab cd ef", 2.0), ["ab ", "cd ", "ef"]);
        // What has no end is broken wherever it is full, and spaces do not begin a row.
        assert_eq!(rows("abcdefg", 1.5), ["abc", "def", "g"]);
        assert_eq!(rows("ab      cd", 1.0), ["ab      ", "cd"]);
        assert_eq!(rows("中文字", 2.0), ["中文", "字"]);
        assert_eq!(rows("中", 0.1), ["中"]);
        assert_eq!(rows("", 1.0), [""]);
        // A character stays one, and so does what is seen in place of another.
        assert_eq!(rows("a\u{202E}b", 1.0), ["a", "[U+202E]", "b"]);
        assert_eq!(rows("e\u{301}e\u{301}", 1.5), ["e\u{301}", "e\u{301}"]);
    }

    #[test]
    fn a_tab_goes_to_the_next_stop() {
        let text = "a\tb\t\tc";
        let mut line = line(text, None);
        line.reach(99.0, text, &Ruler::default());
        let mut x = 0.0;
        let ends: Vec<_> = (0..6)
            .map(|n| {
                x += line.width(n, x);
                x
            })
            .collect();
        assert_eq!(ends, [0.5, 2.0, 2.5, 4.0, 6.0, 6.5]);
        assert_eq!(rows(text, 4.0), ["a\tb\t\t", "c"]);
    }

    #[test]
    fn no_more_is_measured_than_is_seen() {
        let text = "ab ".repeat(5_000);
        for wide in [None, Some(20.0)] {
            let pen = Ruler::default();
            let mut line = line(&text, wide);
            assert!(line.reach(20.0, &text, &pen));
            assert!(line.row(0, &text, &pen).is_some());
            assert!(pen.measured.get() < 1_100, "{}", pen.measured.get());
            // And whatever is measured is measured once.
            line.reach(f32::MAX, &text, &pen);
            line.count(&text, &pen);
            line.fit(room(Some(9.0)));
            line.count(&text, &pen);
            assert!(pen.measured.get() < 17_000, "{}", pen.measured.get());
        }
    }

    #[test]
    fn what_is_not_shown_is_said_at_the_end() {
        for (wide, count) in [(None, 2), (Some(1.0), 3)] {
            let mut line = Line::new(0..4, 7, "abcd", true);
            line.fit(room(wide));
            assert_eq!(line.count("abcd", &Ruler::default()), count);
            let last = line.row(count - 1, "abcd", &Ruler::default()).unwrap();
            assert_eq!(line.says(&last), "…还有 7 个字符没有显示");
            assert_eq!(line.start(&last), None);
        }
    }

    #[test]
    fn windows_lays_out_what_goes_from_the_right() {
        let text = "אב\tגד ".repeat(300);
        for wide in [Some(20.0), None] {
            let pen = Ruler::default();
            let mut line = Line::new(0..text.len(), 0, &text, false);
            line.fit(room(wide));
            assert_eq!(line.right, Some(true));
            let count = line.count(&text, &pen);
            let rows: Vec<_> = (0..count)
                .map(|n| line.row(n, &text, &pen).unwrap())
                .collect();
            let all: String = rows.iter().map(|row| line.says(row)).collect();
            assert_eq!(all, text);
            assert_eq!(count == 1, wide.is_none());
            for (n, row) in rows.iter().enumerate() {
                let start = line.start(row).unwrap();
                assert_eq!(line.row_of(start, &text, &pen), n);
            }
        }
        assert_eq!(Line::new(0..4, 0, "אב", true).right, Some(false));
        assert_eq!(Line::new(0..4, 0, "ab", false).right, None);
    }

    #[test]
    fn colours_are_put_on_what_is_shown() {
        let text = "a\0bc\0";
        let mut line = Line::new(10..15, 0, text, true);
        line.fit(room(None));
        line.reach(99.0, text, &Ruler::default());
        let span = |start, end, class| Span { start, end, class };
        let spans = [
            span(0, 11, Class::Note),
            span(11, 13, Class::Text),
            span(13, 14, Class::Word),
        ];
        let colours = line.colours(0..5, &spans, Some, None, &[]);
        let of = |n: usize| (&line.shown[colours[n].0.clone()], colours[n].1);
        assert_eq!(of(0), ("a", Some(Class::Note)));
        assert_eq!(of(1), ("␀", None));
        assert_eq!(of(2), ("b", Some(Class::Text)));
        assert_eq!(of(3), ("c", Some(Class::Word)));
        assert_eq!(of(4), ("␀", None));
        assert_eq!(line.colours(2..3, &spans, Some, None, &[]).len(), 1);
        // What is selected has a colour of its own.
        let over = [(10..12, Some(Class::Name)), (14..15, Some(Class::Gone))];
        let colours = line.colours(0..5, &spans, Some, None, &over);
        let of = |n: usize| (&line.shown[colours[n].0.clone()], colours[n].1);
        assert_eq!(of(0), ("a␀", Some(Class::Name)));
        assert_eq!(of(1), ("b", Some(Class::Text)));
        assert_eq!(of(3), ("␀", Some(Class::Gone)));
    }

    #[test]
    fn places_are_where_they_are_seen() {
        let text = "ab\tc\0中d";
        let ruler = Ruler::default();
        let mut line = line(text, None);
        line.reach(99.0, text, &ruler);
        let row = line.row(0, text, &ruler).unwrap();
        let places = [0, 1, 2, 3, 4, 5, 8, 9];
        let x = [0.0, 0.5, 1.0, 2.0, 2.5, 3.5, 4.5, 5.0];
        for (at, x) in places.into_iter().zip(x) {
            assert_eq!(line.x_of(&row, at), x);
            assert_eq!(line.at_x(&row, x, Near::Edge), at);
            assert_eq!(line.at_x(&row, x + 0.2, Near::Edge), at);
        }
        assert_eq!(line.at_x(&row, 99.0, Near::Within), 8);
        assert_eq!(line.at_x(&row, -1.0, Near::Edge), 0);
        assert_eq!(line.at_x(&row, 1.9, Near::Edge), 3);
        assert_eq!(line.at_x(&row, 1.9, Near::Under), 2);
        assert_eq!(line.at_x(&row, 99.0, Near::Under), 8);
        // Never a part of a character.
        assert_eq!(line.x_of(&row, 6), 3.5);
        let parts = [0..1, 2..4, 8..9];
        let areas = line.areas(&row, &parts);
        assert_eq!(areas, [(0, 0.0, 0.5), (1, 1.0, 1.5), (2, 4.5, 0.5)]);
        // And in each of several rows.
        let rows: Vec<_> = {
            line.fit(room(Some(1.5)));
            (0..line.count(text, &ruler))
                .map(|n| line.row(n, text, &ruler).unwrap())
                .collect()
        };
        let whole = [0..text.len(); 1];
        for row in &rows {
            let of = line.of_row(row);
            assert_eq!(line.areas(row, &whole).len(), 1);
            assert_eq!(line.at_x(row, -1.0, Near::Edge), of.start);
            assert_eq!(line.at_x(row, 99.0, Near::Edge), of.end);
            assert!(line.at_x(row, 99.0, Near::Within) < of.end);
        }
    }
}

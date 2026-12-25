//! One line of the text, as rows on the screen. It is measured from its beginning only as far as it is seen: a line may be as
//! long as the file.

use std::ops::Range;

use preview_window::{Cluster, Code};

use crate::character::{begins_right, is_from_right, show, Characters};
use crate::lex::{Class, Span};

/// Measures in units, for letters of one unit. Windows does, but for the tests.
pub(crate) trait Pen {
    fn clusters(&self, text: &str) -> Vec<Cluster>;
    /// Windows' own rows of a text that goes from the right: how many bytes are in each, and how wide the widest is.
    fn rows(&self, code: &Code) -> preview_window::Rows;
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
    /// Of a line with letters from the right, if it is only as wide as that.
    pub seen: f32,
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
    Of(usize, usize),
    /// How many characters are not shown.
    Left(usize),
}

/// Rows of one text Windows laid out.
#[derive(Clone, Debug)]
pub(crate) struct Block {
    pub shown: Range<usize>,
    pub room: f32,
    rows: Vec<Range<usize>>,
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
    pub blocks: Vec<Block>,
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
            blocks: Vec::new(),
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
            let seen = self.right.is_none() || had.seen == room.seen;
            had.wide == room.wide && had.digit == room.digit && seen
        });
        if !is_same {
            self.room = Some(room);
            self.rows.clear();
            self.blocks.clear();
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
        let cell = match row {
            Row::Cells(cells) => cells.start,
            Row::Of(block, n) => {
                let start = self.blocks[*block].rows[*n].start;
                self.cells.partition_point(|c| c.shown as usize <= start)
            }
            Row::Left(_) => return None,
        };
        Some(
            cell.checked_sub(1)
                .map_or(0, |n| self.cells[n].end as usize),
        )
    }

    /// What is seen in a row.
    pub fn says(&self, row: &Row) -> String {
        match row {
            Row::Cells(cells) => self.shown[self.within(cells)].into(),
            Row::Of(block, n) => self.shown[self.blocks[*block].rows[*n].clone()].into(),
            Row::Left(left) => format!("…还有 {left} 个字符没有显示"),
        }
    }

    /// Where these are in what is shown.
    pub fn within(&self, cells: &Range<usize>) -> Range<usize> {
        let end = |n: usize| n.checked_sub(1).map_or(0, |n| self.cells[n].shown as usize);
        end(cells.start)..end(cells.end)
    }

    /// The cells of a part of what is shown, that begins and ends with one.
    pub fn cells_in(&self, shown: &Range<usize>) -> Range<usize> {
        let upto = |at: usize| self.cells.partition_point(|c| c.shown as usize <= at);
        upto(shown.start)..upto(shown.end)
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

    /// What there is of `spans` in these cells, in what is shown, and what is written out as `signs`.
    pub fn colours<C: Copy + PartialEq>(
        &self,
        cells: Range<usize>,
        spans: &[Span],
        colour: impl Fn(Class) -> C,
        signs: C,
    ) -> Vec<(Range<usize>, C)> {
        let mut all: Vec<(Range<usize>, C)> = Vec::new();
        let mut spans = spans.iter().peekable();
        for n in cells {
            let at = self.within(&(n..n + 1));
            let start =
                self.range.start + n.checked_sub(1).map_or(0, |n| self.cells[n].end as usize);
            while spans.next_if(|span| span.end as usize <= start).is_some() {}
            let span = spans.peek().filter(|span| span.start as usize <= start);
            let with = match span {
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
            self.blocks(room, from_right, text, pen);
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

    fn blocks(&mut self, room: Room, from_right: bool, text: &str, pen: &dyn Pen) {
        let from = self.blocks.last().map_or(0, |b| b.shown.end);
        // With what was left of a word before.
        if self.shown.len() - from < PIECE && !self.is_whole() {
            self.grow(text, None);
        }
        let mut shown = from..self.shown.len();
        if !self.is_whole() {
            // The letters of a word have to be laid out together.
            let ends = self.shown[shown.clone()].rfind([' ', '\t']);
            shown.end = ends.map_or(shown.end, |n| from + n + 1);
        }
        let mut code = Code {
            text: &self.shown[shown.clone()].replace('\t', " "),
            size: 1.0,
            high: 1.0,
            room: room.wide.unwrap_or(f32::INFINITY),
            from_right,
        };
        let mut rows = pen.rows(&code);
        if room.wide.is_none() {
            // Now that it is known how wide it is, it can be at the right of that.
            code.room = (rows.wide * 1.001 + 0.1).max(room.seen);
            rows = pen.rows(&code);
        }
        self.wide = self.wide.max(rows.wide);
        let block = self.blocks.len();
        let mut at = shown.start;
        let ranges = rows.long.iter().map(|long| {
            let start = at;
            at = (at + long).min(shown.end);
            start..at
        });
        let mut ranges: Vec<_> = ranges.collect();
        if ranges.is_empty() {
            ranges.push(shown.clone());
        }
        self.rows
            .extend((0..ranges.len()).map(|n| Row::Of(block, n)));
        let is_last = shown.end == self.shown.len() && self.is_whole();
        let room = code.room;
        self.blocks.push(Block {
            shown,
            room,
            rows: ranges,
        });
        if is_last {
            self.end_rows();
        }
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

        fn rows(&self, code: &Code) -> preview_window::Rows {
            let long: Vec<_> = code.text.chars().map(char::len_utf8).collect();
            let most = if code.room.is_finite() {
                code.room as usize
            } else {
                usize::MAX
            };
            preview_window::Rows {
                long: long.chunks(most).map(|row| row.iter().sum()).collect(),
                wide: long.len().min(most) as f32,
            }
        }
    }

    pub fn room(wide: Option<f32>) -> Room {
        Room {
            wide,
            digit: 0.5,
            seen: wide.unwrap_or(10.0),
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
        let text = "אב גד".repeat(300);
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
            // Between two that are laid out there is the end of a word.
            for block in &line.blocks[1..] {
                assert!(line.shown[..block.shown.start].ends_with(' '));
            }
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
        let colours = line.colours(0..5, &spans, Some, None);
        let of = |n: usize| (&line.shown[colours[n].0.clone()], colours[n].1);
        assert_eq!(of(0), ("a", Some(Class::Note)));
        assert_eq!(of(1), ("␀", None));
        assert_eq!(of(2), ("b", Some(Class::Text)));
        assert_eq!(of(3), ("c", Some(Class::Word)));
        assert_eq!(of(4), ("␀", None));
        assert_eq!(line.colours(2..3, &spans, Some, None).len(), 1);
    }
}

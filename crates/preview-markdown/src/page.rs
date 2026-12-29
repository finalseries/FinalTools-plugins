//! Which part of a document is seen. Nobody knows how high all of it is: only what is seen is laid out, and a little around
//! it. So where one is is not said as a height but as the row that is the first to be seen, by the text it begins with.
//! Whatever gets another height above it, or because the window is another one, that row stays where it is.

use std::collections::BTreeMap;

/// How high something is that was laid out, and where its rows begin.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct High {
    pub all: f32,
    /// Of each row what it begins with, and how far down that is. In order.
    pub rows: Vec<(u32, f32)>,
}

/// What [`Page::settle`] is told of what there is.
pub(crate) struct On<'a, T> {
    pub count: usize,
    /// How much is seen, in units.
    pub high: f32,
    /// How large the letters are.
    pub size: f32,
    /// Whatever else the rows depend on.
    pub wide: f32,
    pub lay: &'a dyn Fn(usize) -> (High, T),
}

/// The first that is seen: some way down from where that row begins, in letters, for they may get larger.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Top {
    item: usize,
    row: u32,
    by: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum To {
    End,
    /// So much of that one is above.
    Item(usize, f32),
}

#[derive(Debug)]
pub(crate) struct Page<T> {
    laid: BTreeMap<usize, (High, T)>,
    /// What they were laid out for.
    of: Option<(f32, f32)>,
    top: Top,
    to: Option<To>,
    by: f32,
    /// How much was seen.
    high: f32,
    /// Which are seen, and how far down each begins.
    pub seen: Vec<(usize, f32)>,
}

impl<T> Default for Page<T> {
    fn default() -> Page<T> {
        Page {
            laid: BTreeMap::new(),
            of: None,
            top: Top::default(),
            // A row may begin further down than its item.
            to: Some(To::Item(0, 0.0)),
            by: 0.0,
            high: 0.0,
            seen: Vec::new(),
        }
    }
}

/// As much as comes of adding up.
const LITTLE: f32 = 0.01;

impl<T> Page<T> {
    /// Down by so many units.
    pub fn by(&mut self, by: f32) {
        self.by += by;
    }

    pub fn start(&mut self) {
        self.go(0, 0.0);
    }

    pub fn end(&mut self) {
        (self.to, self.by) = (Some(To::End), 0.0);
    }

    /// Has that one be the first that is seen, or what comes after so much of it.
    pub fn go(&mut self, item: usize, part: f32) {
        (self.to, self.by) = (Some(To::Item(item, part)), 0.0);
    }

    /// It is to be seen at its end, once it is drawn.
    pub fn goes_to_end(&self) -> bool {
        self.to == Some(To::End)
    }

    /// That one is so much higher than was thought.
    pub fn grow(&mut self, item: usize, by: f32) {
        if let Some((high, _)) = self.laid.get_mut(&item) {
            high.all += by;
        }
    }

    /// The first that is seen, and how much of it is not.
    pub fn top(&self) -> (usize, f32) {
        if let Some(To::Item(item, part)) = self.to {
            return (item, part);
        }
        let part = self.seen.first().and_then(|(item, y)| {
            let (high, _) = self.laid.get(item)?;
            Some(-y / high.all.max(1.0))
        });
        (self.top.item, part.unwrap_or(0.0).clamp(0.0, 1.0))
    }

    /// The item that is the first to be seen, and with what the first row of it begins that is.
    pub fn first(&self) -> (usize, u32) {
        match self.to {
            Some(To::Item(item, _)) => (item, 0),
            _ => (self.top.item, self.top.row),
        }
    }

    /// That one, which is laid out if it is not yet.
    pub fn get(&mut self, on: &On<T>, item: usize) -> &(High, T) {
        self.high(on, item);
        &self.laid[&item]
    }

    pub fn laid(&self, item: usize) -> Option<&(High, T)> {
        self.laid.get(&item)
    }

    /// The first row that is seen may get another height, as one with a picture that is not there yet: then the first one
    /// after it that `stays` is the one that keeps its place, by what it begins with, and what is before that goes up. Not at
    /// the start of a document, which is still seen from its start then.
    pub fn hold(&mut self, stays: impl Fn(&T, u32) -> bool) {
        let Some((_, size)) = self.of.filter(|_| self.to.is_none()) else {
            return;
        };
        let is_start = (self.top.item, self.top.row) == (0, 0) && self.top.by <= LITTLE;
        let first = self.laid.get(&self.top.item);
        if is_start || first.is_none_or(|(_, what)| stays(what, self.top.row)) {
            return;
        }
        for (item, y) in &self.seen {
            let Some((high, what)) = self.laid.get(item) else {
                continue;
            };
            for (row, at) in &high.rows {
                let down = y + at;
                if down >= self.high - LITTLE {
                    return;
                }
                if down >= -LITTLE && stays(what, *row) {
                    (self.top.item, self.top.row) = (*item, *row);
                    self.top.by = -down / size;
                    return;
                }
            }
        }
    }

    /// Something is as high as it was not, or is another one now: `to` says where that is which was the first in an item, by
    /// that and by what the row begins with. That row stays where it is.
    pub fn renew(&mut self, to: impl FnOnce(usize, u32) -> (usize, u32)) {
        if let Some(To::Item(item, _)) = &mut self.to {
            *item = to(*item, 0).0;
        } else {
            (self.top.item, self.top.row) = to(self.top.item, self.top.row);
        }
        self.laid.clear();
        self.seen.clear();
    }

    /// All that are laid out, and how far down each begins. First those that are seen.
    pub fn all(&self) -> Vec<(usize, f32)> {
        let mut all = self.seen.clone();
        let (Some(first), Some(last)) = (all.first().copied(), all.last().copied()) else {
            return all;
        };
        let high = |item: usize| self.laid.get(&item).map(|(high, _)| high.all);
        let (mut item, mut y) = last;
        while let (Some(own), Some(_)) = (high(item), high(item + 1)) {
            (item, y) = (item + 1, y + own);
            all.push((item, y));
        }
        let (mut item, mut y) = first;
        while let Some(own) = item.checked_sub(1).and_then(high) {
            (item, y) = (item - 1, y - own);
            all.push((item, y));
        }
        all
    }

    /// How many are laid out.
    #[cfg(test)]
    fn count(&self) -> usize {
        self.laid.len()
    }

    fn high(&mut self, on: &On<T>, item: usize) -> f32 {
        self.laid
            .entry(item)
            .or_insert_with(|| (on.lay)(item))
            .0
            .all
    }

    /// Goes where it is to go, and finds what is seen there.
    pub fn settle(&mut self, on: &On<T>) {
        self.seen.clear();
        self.high = on.high;
        let Some(last) = on.count.checked_sub(1) else {
            return;
        };
        if self.of.replace((on.wide, on.size)) != Some((on.wide, on.size)) {
            self.laid.clear();
        }
        let stays = self.to.is_none() && self.by == 0.0;
        let (mut item, mut y) = match self.to.take() {
            Some(To::End) => (last, f32::MAX),
            Some(To::Item(item, part)) => {
                let item = item.min(last);
                (item, part * self.high(on, item))
            }
            None => {
                let item = self.top.item.min(last);
                let y = self.row(on, item);
                (item, y + self.top.by * on.size)
            }
        };
        let before = (item, y);
        if y < f32::MAX {
            y += std::mem::take(&mut self.by);
            (item, y) = self.walk(on, last, item, y);
        }
        if !self.look(on, last, item, y) && (item, y) != (0, 0.0) {
            // There is less than there is room for: its end is at the bottom.
            let end = self.high(on, last) - on.high;
            (item, y) = self.walk(on, last, last, end);
            self.look(on, last, item, y);
        }
        self.by = 0.0;
        // Where nobody moved it the letter stays the one it was, though it may be in the middle of a row by now. If it was the
        // first of that row from then on, each other width would have it a little further up.
        if !stays || before != (item, y) || item != self.top.item {
            self.top = self.found(on, item, y);
        }
        self.around(on, last);
    }

    /// The row that is there, and how far down in it that is.
    fn found(&self, on: &On<T>, item: usize, y: f32) -> Top {
        let (high, _) = &self.laid[&item];
        let n = high.rows.partition_point(|(_, at)| *at <= y + LITTLE);
        let (row, at) = high
            .rows
            .get(n.saturating_sub(1))
            .copied()
            .unwrap_or_default();
        let by = (y - at) / on.size;
        Top { item, row, by }
    }

    /// How far down in that one the row is that was seen first.
    fn row(&mut self, on: &On<T>, item: usize) -> f32 {
        self.high(on, item);
        let (high, _) = &self.laid[&item];
        let n = high.rows.partition_point(|(row, _)| *row <= self.top.row);
        let row = high.rows.get(n.saturating_sub(1));
        row.map_or(0.0, |(_, at)| *at)
    }

    /// Which one is there, and how far down in it.
    fn walk(&mut self, on: &On<T>, last: usize, mut item: usize, mut y: f32) -> (usize, f32) {
        while y < 0.0 && item > 0 {
            item -= 1;
            y += self.high(on, item);
        }
        while item < last {
            let high = self.high(on, item);
            if y < high {
                break;
            }
            y -= high;
            item += 1;
        }
        (item, y.max(0.0))
    }

    /// Finds those there is room for. Whether there are enough.
    fn look(&mut self, on: &On<T>, last: usize, from: usize, y: f32) -> bool {
        self.seen.clear();
        if y == f32::MAX {
            return false;
        }
        let mut y = -y;
        for item in from..=last {
            if y >= on.high - LITTLE {
                return true;
            }
            self.seen.push((item, y));
            y += self.high(on, item);
        }
        y >= on.high - LITTLE
    }

    /// Lays out half as much again as is seen, before it and after it, so that it is there when it is moved. What is further
    /// away is let go of.
    fn around(&mut self, on: &On<T>, last: usize) {
        let more = on.high / 2.0;
        let (Some((first, y)), Some((end, under))) =
            (self.seen.first().copied(), self.seen.last().copied())
        else {
            return;
        };
        let (mut from, mut room) = (first, more + y);
        while room > 0.0 && from > 0 {
            from -= 1;
            room -= self.high(on, from);
        }
        let (mut to, mut y) = (end, under + self.high(on, end));
        while y < on.high + more && to < last {
            to += 1;
            y += self.high(on, to);
        }
        self.laid.retain(|item, _| (from..=to).contains(item));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// Each has as many rows as is said, 10 letters high at a size of 1, and the letters of a row are fewer when it is not
    /// as wide.
    struct Test {
        rows: Vec<usize>,
        high: f32,
        size: f32,
        wide: f32,
        laid: Cell<usize>,
        page: Page<usize>,
    }

    impl Test {
        fn new(rows: impl IntoIterator<Item = usize>) -> Test {
            Test {
                rows: rows.into_iter().collect(),
                high: 100.0,
                size: 1.0,
                wide: 40.0,
                laid: Cell::new(0),
                page: Page::default(),
            }
        }

        /// The number of the first letter that is seen in its item, and how far down that is.
        fn settle(&mut self) -> (usize, u32, f32) {
            let lay = |n: usize| {
                self.laid.set(self.laid.get() + 1);
                let letters = self.rows[n] * 40;
                let high = 10.0 * self.size;
                let rows = (0..letters).step_by(self.wide as usize).enumerate();
                let rows: Vec<_> = rows.map(|(n, at)| (at as u32, n as f32 * high)).collect();
                let all = rows.len() as f32 * high;
                (High { all, rows }, n)
            };
            let on = On {
                count: self.rows.len(),
                high: self.high,
                size: self.size,
                wide: self.wide,
                lay: &lay,
            };
            self.page.settle(&on);
            let Top { item, row, by } = self.page.top;
            (item, row, by)
        }
    }

    #[test]
    fn it_is_moved_by_units_and_not_past_its_ends() {
        let mut test = Test::new([3; 100]);
        assert_eq!(test.settle(), (0, 0, 0.0));
        test.page.by(-50.0);
        assert_eq!(test.settle(), (0, 0, 0.0));
        test.page.by(45.0);
        assert_eq!(test.settle(), (1, 40, 5.0));
        test.page.by(-10.0);
        assert_eq!(test.settle(), (1, 0, 5.0));
        test.page.by(1e9);
        // 3,000 in all, of which 100 are seen.
        assert_eq!(test.settle(), (96, 80, 0.0));
        test.page.start();
        assert_eq!(test.settle(), (0, 0, 0.0));
        test.page.end();
        assert_eq!(test.settle(), (96, 80, 0.0));
        let (last, y) = *test.page.seen.last().unwrap();
        assert_eq!((last, y), (99, 70.0));
    }

    #[test]
    fn what_is_short_stays_at_the_top() {
        let mut test = Test::new([1, 2, 1]);
        for _ in 0..2 {
            assert_eq!(test.settle(), (0, 0, 0.0));
            test.page.end();
        }
        test.page.by(30.0);
        assert_eq!(test.settle(), (0, 0, 0.0));
        let mut none = Test::new([]);
        none.page.end();
        none.settle();
        assert!(none.page.seen.is_empty());
        assert_eq!(none.page.top(), (0, 0.0));
    }

    #[test]
    fn only_what_is_near_is_laid_out() {
        let mut test = Test::new([2; 100_000]);
        test.settle();
        // Five of them are seen, and half as many after them.
        assert!(test.laid.get() <= 9, "{}", test.laid.get());
        test.page.go(50_000, 0.0);
        test.settle();
        assert!(test.page.count() <= 11, "{}", test.page.count());
        let before = test.laid.get();
        // What comes next is there already.
        test.page.by(20.0);
        test.settle();
        assert!(test.laid.get() - before <= 1);
        test.page.end();
        test.settle();
        assert!(test.laid.get() - before <= 11 && test.page.count() <= 11);
    }

    #[test]
    fn the_same_row_is_seen_when_the_rows_are_others() {
        let mut test = Test::new([1, 1, 50, 1, 9, 9]);
        test.page.go(2, 0.4);
        assert_eq!(test.settle(), (2, 800, 0.0));
        // Half as wide: the row begins with the same letter, twice as far down.
        test.wide = 20.0;
        assert_eq!(test.settle(), (2, 800, 0.0));
        assert_eq!(test.page.seen[0], (2, -400.0));
        // Larger as well.
        test.size = 2.0;
        assert_eq!(test.settle(), (2, 800, 0.0));
        // Between two rows it stays as far.
        test.page.by(10.0);
        assert_eq!(test.settle(), (2, 800, 5.0));
        test.size = 1.0;
        assert_eq!(test.settle(), (2, 800, 5.0));
        // As wide as before, the letter is in the middle of a row.
        test.page.by(5.0);
        assert_eq!(test.settle(), (2, 820, 0.0));
        test.wide = 40.0;
        test.settle();
        assert_eq!(test.page.seen[0], (2, -200.0));
    }

    #[test]
    fn it_does_not_wander_off_while_the_window_is_made_wider() {
        let mut test = Test::new([1, 1, 50, 1, 9, 9]);
        test.page.go(2, 0.4);
        test.settle();
        let before = test.page.seen.clone();
        for wide in [41.0, 39.0, 57.0, 33.0, 41.0, 40.0] {
            test.wide = wide;
            assert_eq!(test.settle(), (2, 800, 0.0));
        }
        assert_eq!(test.page.seen, before);
        test.wide = 41.0;
        test.settle();
        // Moved from there on it goes by what is seen.
        test.page.by(10.0);
        assert_eq!(test.settle(), (2, 820, 0.0));
    }

    #[test]
    fn one_that_is_higher_than_thought_moves_what_is_below() {
        let mut test = Test::new([1; 100]);
        test.settle();
        assert_eq!(test.page.seen[3], (3, 30.0));
        test.page.grow(1, 25.0);
        test.settle();
        assert_eq!(test.page.seen[1..4], [(1, 10.0), (2, 45.0), (3, 55.0)]);
    }

    #[test]
    fn what_grows_above_moves_nothing() {
        let mut test = Test::new([5, 1, 1, 30, 30]);
        test.page.go(3, 0.1);
        test.settle();
        let before = test.page.seen.clone();
        // As when a picture comes.
        test.rows[1] = 40;
        test.page.of = None;
        test.settle();
        assert_eq!(test.page.seen, before);
    }

    #[test]
    fn it_says_where_it_is() {
        let mut test = Test::new([4; 50]);
        test.settle();
        test.page.by(50.0);
        test.settle();
        assert_eq!(test.page.top(), (1, 0.25));
        test.page.go(7, 0.5);
        assert_eq!(test.page.top(), (7, 0.5));
        test.settle();
        assert_eq!(test.page.top(), (7, 0.5));
        // There is no such one any more.
        test.rows.truncate(3);
        test.page.of = None;
        test.settle();
        assert_eq!(test.page.top(), (0, 0.5));
    }

    #[test]
    fn a_picture_that_comes_late_moves_nothing_that_is_read() {
        let mut test = Test::new([3; 40]);
        test.page.go(20, 0.4);
        test.settle();
        let before = test.page.seen.clone();
        let all = test.page.all();
        assert!(all.starts_with(&before) && all.len() > before.len());
        for (item, y) in &all {
            assert_eq!(*y, before[0].1 + (*item as f32 - before[0].0 as f32) * 30.0);
        }
        // Above what is seen something is ten times as high, and one that was one is two.
        test.rows[18] = 30;
        test.rows.insert(3, 3);
        test.page.renew(|item, row| (item + 1, row));
        test.settle();
        let after: Vec<_> = before.iter().map(|(item, y)| (item + 1, *y)).collect();
        assert_eq!(test.page.seen, after);
        // Where it is to go before it was seen is somewhere else as well.
        test.page.go(5, 0.0);
        test.page.renew(|item, _| (item + 2, 0));
        test.settle();
        assert_eq!(test.page.seen[0], (7, 0.0));
    }

    #[test]
    fn what_is_read_stays_though_a_picture_is_the_first_that_is_seen() {
        let grown = |first: usize, part: f32, stays: &dyn Fn(usize) -> bool| {
            let mut test = Test::new([1; 40]);
            test.page.go(first, part);
            test.settle();
            test.page.hold(|item, _| stays(*item));
            test.rows[first] = 21;
            test.page.renew(|item, row| (item, row));
            test.settle();
            test.page.seen[0]
        };
        // The one after it is still 10 below the upper edge, or 5 if only half of it was seen.
        assert_eq!(grown(4, 0.0, &|item| item != 4), (4, -200.0));
        assert_eq!(grown(4, 0.5, &|item| item != 4), (4, -205.0));
        // It is the first of several.
        assert_eq!(grown(4, 0.0, &|item| item > 6), (4, -200.0));
        // At the start it is seen from the start, and where nothing else is seen, from where it was.
        assert_eq!(grown(0, 0.0, &|item| item != 0), (0, 0.0));
        assert_eq!(grown(4, 0.0, &|item| item > 20), (4, 0.0));
        assert_eq!(grown(4, 0.0, &|_| true), (4, 0.0));
    }
}

//! Entries one below the other, all of the same height, of which some are seen: numbers only, in units.

use std::ops::Range;

/// The bar that says where one is, if not all are seen, is at least so high.
const LEAST: f32 = 28.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct List {
    count: usize,
    /// How high each is, and how much of them all is seen.
    entry: f32,
    high: f32,
    /// How far they are moved up.
    up: f32,
}

impl List {
    /// The same one is at the upper edge afterwards, unless there is no such any more.
    pub fn set(&mut self, count: usize, entry: f32, high: f32) {
        let entry = entry.max(1.0);
        if self.entry > 0.0 {
            self.up *= entry / self.entry;
        }
        (self.count, self.entry, self.high) = (count, entry, high.max(0.0));
        self.by(0.0);
    }

    fn most(&self) -> f32 {
        (self.count as f32 * self.entry - self.high).max(0.0)
    }

    fn to(&mut self, up: f32) -> bool {
        let up = up.clamp(0.0, self.most());
        std::mem::replace(&mut self.up, up) != up
    }

    /// Whether anything else is seen than before.
    pub fn by(&mut self, by: f32) -> bool {
        self.to(self.up + by)
    }

    /// Has this one be seen, and moves them no further than that takes.
    pub fn show(&mut self, n: usize) -> bool {
        let top = n.min(self.count.saturating_sub(1)) as f32 * self.entry;
        // One that is higher than there is room for is seen from its beginning.
        let least = (top + self.entry - self.high).min(top);
        self.to(self.up.clamp(least, top))
    }

    /// Those of which something is seen.
    pub fn seen(&self) -> Range<usize> {
        if self.entry <= 0.0 || self.high <= 0.0 {
            return 0..0;
        }
        let first = (self.up / self.entry) as usize;
        let end = ((self.up + self.high) / self.entry).ceil() as usize;
        first.min(self.count)..end.min(self.count)
    }

    /// How far below the upper edge that one begins.
    pub fn top(&self, n: usize) -> f32 {
        n as f32 * self.entry - self.up
    }

    /// The one that is there.
    pub fn at(&self, y: f32) -> Option<usize> {
        let y = y + self.up;
        let n = (y >= 0.0 && self.entry > 0.0).then(|| (y / self.entry) as usize)?;
        (n < self.count).then_some(n)
    }

    /// How many are seen whole at once.
    pub fn page(&self) -> usize {
        ((self.high / self.entry.max(1.0)) as usize).max(1)
    }

    /// Where the bar begins, and how high it is.
    pub fn bar(&self) -> Option<(f32, f32)> {
        let most = self.most();
        if most <= 0.0 {
            return None;
        }
        let bar = self.high * self.high / (most + self.high);
        let bar = bar.max(LEAST).min(self.high);
        Some((self.up / most * (self.high - bar), bar))
    }

    /// The bar is to begin there.
    pub fn drag(&mut self, from: f32) -> bool {
        let Some((_, bar)) = self.bar() else {
            return false;
        };
        self.to(from / (self.high - bar).max(1.0) * self.most())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(count: usize) -> List {
        let mut list = List::default();
        list.set(count, 100.0, 450.0);
        list
    }

    #[test]
    fn one_that_is_to_be_seen_is_and_no_more_is_moved_than_that_takes() {
        let mut list = list(5_000);
        assert_eq!((list.seen(), list.page()), (0..5, 4));
        assert!(!list.show(3), "it is seen already");
        assert!(list.show(4));
        assert_eq!((list.top(4), list.seen()), (350.0, 0..5));
        assert!(list.show(4_999));
        assert_eq!((list.top(4_999), list.seen()), (350.0, 4_995..5_000));
        assert!(!list.by(1.0), "that is the end");
        assert!(list.show(9) && list.top(9) == 0.0);
        assert!(list.show(usize::MAX) && list.seen().end == 5_000);
        // There are fewer by now.
        list.set(3, 100.0, 450.0);
        assert_eq!((list.seen(), list.bar()), (0..3, None));
        // None of it is as high as this.
        list.set(3, 900.0, 450.0);
        assert!(list.show(1) && list.top(1) == 0.0);
    }

    #[test]
    fn the_same_one_is_at_the_top_when_they_are_of_another_height() {
        let mut list = list(100);
        list.by(1_050.0);
        assert_eq!(list.at(0.0), Some(10));
        list.set(100, 40.0, 450.0);
        assert_eq!((list.at(0.0), list.top(10)), (Some(10), -20.0));
        assert_eq!((list.at(449.0), list.at(-9_000.0)), (Some(21), None));
        list.set(2, 40.0, 450.0);
        assert_eq!(list.at(90.0), None, "there is none");
    }

    #[test]
    fn the_bar_goes_from_one_end_to_the_other() {
        let mut list = list(5_000);
        assert_eq!(list.bar(), Some((0.0, LEAST)));
        assert!(list.drag(9_000.0));
        assert_eq!(list.bar(), Some((450.0 - LEAST, LEAST)));
        assert_eq!(list.seen().end, 5_000);
        assert!(list.drag(-5.0) && list.seen().start == 0);
        let nothing = List::default();
        assert_eq!(
            (nothing.seen(), nothing.at(0.0), nothing.bar()),
            (0..0, None, None)
        );
    }
}

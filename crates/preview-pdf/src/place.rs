//! Where the pages are, one below the other, and how large: numbers only. All are dots of the screen, from the upper left
//! corner of where the content is; a scale of 1 is a point of the file for 4/3 of a unit.
//!
//! A page that is to fit has a scale of its own, whichever the others have. So it fits already when one gets to it, and
//! nothing moves under whoever has stopped there.

use std::ops::Range;

use crate::part::POINTS;

/// One press of a key or a button, or one notch of the wheel.
const STEP: f64 = 1.25;
const LEAST: f64 = 0.25;
const MOST: f64 = 8.0;
/// Of a point, in units.
const POINT: f64 = 4.0 / 3.0;
/// Between two pages, in units.
const GAP: f64 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum How {
    /// As wide as there is room.
    Width,
    /// All of a page is seen.
    Whole,
    /// So large, whatever becomes of the window.
    At(f64),
}

/// A part of a page, in dots of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Part {
    pub at: (u32, u32),
    pub area: (u32, u32),
}

#[derive(Debug)]
pub(crate) struct Place {
    /// In points, the right way up.
    pages: Vec<(f64, f64)>,
    room: (f64, f64),
    /// How many dots a unit is.
    unit: f64,
    how: How,
    /// Where each page begins, and where one after the last would.
    tops: Vec<f64>,
    /// How far from the middle of the pages to the right the middle of what is seen is, and how far down its upper edge.
    at: (f64, f64),
}

impl Default for Place {
    fn default() -> Place {
        Place {
            pages: Vec::new(),
            room: (1.0, 1.0),
            unit: 1.0,
            how: How::Width,
            tops: vec![0.0],
            at: (0.0, 0.0),
        }
    }
}

impl Place {
    pub fn count(&self) -> usize {
        self.pages.len()
    }

    pub fn how(&self) -> How {
        self.how
    }

    pub fn unit(&self) -> f64 {
        self.unit
    }

    pub fn room(&self) -> (u32, u32) {
        (self.room.0 as u32, self.room.1 as u32)
    }

    /// More pages, after those there are.
    pub fn add(&mut self, sizes: impl IntoIterator<Item = (f64, f64)>) {
        let from = self.pages.len();
        let side = |n: f64| if n > 0.0 { n.clamp(1.0, POINTS) } else { 1.0 };
        self.pages
            .extend(sizes.into_iter().map(|(w, h)| (side(w), side(h))));
        self.measure(from);
        self.settle();
    }

    /// Finds out again where the pages from this one on are.
    fn measure(&mut self, from: usize) {
        self.tops.truncate(from + 1);
        let mut top = self.tops[from];
        for page in from..self.pages.len() {
            top += f64::from(self.size(page).1) + (GAP * self.unit).round();
            self.tops.push(top);
        }
    }

    /// How large this one is seen.
    fn scale_of(&self, page: usize) -> f64 {
        let (w, h) = self.pages.get(page).copied().unwrap_or((1.0, 1.0));
        let dots = POINT * self.unit;
        let (wide, high) = (self.room.0 / (w * dots), self.room.1 / (h * dots));
        match self.how {
            How::Width => wide.min(MOST),
            How::Whole => wide.min(high).min(MOST),
            How::At(scale) => scale,
        }
    }

    pub fn scale(&self) -> f64 {
        self.scale_of(self.current())
    }

    pub fn size(&self, page: usize) -> (u32, u32) {
        let by = self.scale_of(page) * POINT * self.unit;
        let (w, h) = self.pages.get(page).copied().unwrap_or((1.0, 1.0));
        let side = |n: f64| (n * by).round().max(1.0) as u32;
        (side(w), side(h))
    }

    /// Where the upper left corner of a page is.
    pub fn corner(&self, page: usize) -> (i64, i64) {
        let width = f64::from(self.size(page).0);
        let left = (self.room.0 - width) / 2.0 - self.at.0;
        (
            left.floor() as i64,
            (self.tops[page] - self.at.1).round() as i64,
        )
    }

    /// Those of which something is seen.
    pub fn seen(&self) -> Range<usize> {
        if self.pages.is_empty() {
            return 0..0;
        }
        let end = |n: usize| self.tops[n] + f64::from(self.size(n).1);
        let last = self.pages.len();
        let mut first = self.tops[..last].partition_point(|top| *top <= self.at.1);
        first = first.saturating_sub(1);
        if end(first) <= self.at.1 && first + 1 < last {
            first += 1;
        }
        let below = self.at.1 + self.room.1;
        let after = self.tops[..last].partition_point(|top| *top < below);
        first..after.max(first + 1)
    }

    /// What is seen of that page. None if that is nothing.
    pub fn part(&self, page: usize) -> Option<Part> {
        let ((x, y), (w, h)) = (self.corner(page), self.size(page));
        let side = |at: i64, length: u32, room: f64| {
            let from = (-at).clamp(0, length.into());
            let to = (room as i64 - at).clamp(from, length.into());
            (from as u32, (to - from) as u32)
        };
        let ((x, w), (y, h)) = (side(x, w, self.room.0), side(y, h, self.room.1));
        (w > 0 && h > 0).then_some(Part {
            at: (x, y),
            area: (w, h),
        })
    }

    /// The one that most is seen of, and of two the first.
    pub fn current(&self) -> usize {
        let mut most = (0, self.seen().start);
        for page in self.seen() {
            let area = self
                .part(page)
                .map_or(0, |p| u64::from(p.area.0) * u64::from(p.area.1));
            if area > most.0 {
                most = (area, page);
            }
        }
        most.1
    }

    /// How far down it can go: up to where the last page is alone, so that each can be gone to.
    fn most(&self) -> f64 {
        let Some(last) = self.pages.len().checked_sub(1) else {
            return 0.0;
        };
        let end = self.tops[last] + f64::from(self.size(last).1);
        (end - self.room.1).max(self.tops[last]).max(0.0)
    }

    fn settle(&mut self) {
        let high = f64::from(self.size(0).1);
        self.at.1 = if self.pages.len() == 1 && high <= self.room.1 {
            -((self.room.1 - high) / 2.0).floor()
        } else {
            self.at.1.clamp(0.0, self.most())
        };
        let over = self.seen().map(|page| {
            let wide = f64::from(self.size(page).0);
            ((wide - self.room.0) / 2.0).max(0.0)
        });
        let over = over.fold(0.0, f64::max);
        self.at.0 = self.at.0.clamp(-over, over);
    }

    /// What is seen, in a room of this size from now on. Whether that is another one.
    pub fn set_room(&mut self, room: (u32, u32), unit: f64) -> bool {
        let room = (f64::from(room.0.max(1)), f64::from(room.1.max(1)));
        if (room, unit) == (self.room, self.unit) {
            return false;
        }
        self.keep(|place| {
            (place.room, place.unit) = (room, unit);
        });
        true
    }

    /// Whatever `how` changes about how large the pages are, the same is at the upper edge afterwards, and the current page is
    /// still that.
    fn keep(&mut self, how: impl FnOnce(&mut Place)) {
        let (page, part) = self.top();
        let current = self.current();
        let aside = self.at.0 / f64::from(self.size(current).0);
        how(self);
        self.measure(0);
        self.at.0 = aside * f64::from(self.size(current).0);
        self.put_top(page, part);
        if self.how == How::Whole || self.current() != current {
            self.go(current);
        }
    }

    /// The page at the upper edge, and how much of it is above that.
    fn top(&self) -> (usize, f64) {
        let page = self.tops.partition_point(|top| *top <= self.at.1);
        let page = page.clamp(1, self.pages.len().max(1)) - 1;
        (page, self.above(page))
    }

    fn above(&self, page: usize) -> f64 {
        (self.at.1 - self.tops[page]) / f64::from(self.size(page).1)
    }

    fn put_top(&mut self, page: usize, part: f64) {
        self.at.1 = self.tops[page] + (part * f64::from(self.size(page).1)).round();
        self.settle();
    }

    /// The current page and how much of it is above the upper edge: more than nothing, or less if it begins below that.
    pub fn now(&self) -> (usize, f64) {
        let page = self.current();
        (page, self.above(page))
    }

    /// What [`Place::now`] said of another one with this page.
    pub fn restore(&mut self, how: How, page: usize, part: f64) {
        self.how = how;
        self.measure(0);
        if page < self.pages.len() {
            self.put_top(page, if part.is_finite() { part } else { 0.0 });
        }
    }

    /// Whether anything else is seen than before it was `done`.
    fn moves(&mut self, done: impl FnOnce(&mut Place)) -> bool {
        let was = (self.at, self.how);
        done(self);
        self.settle();
        was != (self.at, self.how)
    }

    /// The upper edge of that page at the upper edge. It is seen also if one was at the side of a wider one.
    pub fn go(&mut self, page: usize) -> bool {
        let page = page.min(self.pages.len().saturating_sub(1));
        let over = ((f64::from(self.size(page).0) - self.room.0) / 2.0).max(0.0);
        self.moves(|place| {
            place.at = (place.at.0.clamp(-over, over), place.tops[page]);
        })
    }

    /// By so many dots to the right and down.
    pub fn by(&mut self, x: f64, y: f64) -> bool {
        self.moves(|place| {
            place.at.0 += x;
            place.at.1 += y;
        })
    }

    pub fn next(&mut self) -> bool {
        let page = self.current() + 1;
        page < self.pages.len() && self.go(page)
    }

    pub fn before(&mut self) -> bool {
        // Of small pages the one before may be seen already, and is not above.
        let above = |page: &usize| self.tops[*page] < self.at.1;
        let page = (0..self.current()).rev().find(above);
        self.go(page.unwrap_or(0))
    }

    /// The part of all there is that is above the upper edge and that can be, and how much of it is seen.
    pub fn bar(&self) -> Option<(f64, f64)> {
        let most = self.most();
        (most > 0.0).then(|| (self.at.1 / most, self.room.1 / (most + self.room.1)))
    }

    /// Has so much of what can be above the upper edge be there.
    pub fn go_part(&mut self, part: f64) -> bool {
        let most = self.most();
        self.moves(|place| place.at.1 = most * part.clamp(0.0, 1.0))
    }

    /// Has it fit from now on.
    pub fn fit(&mut self, how: How) -> bool {
        let was = (self.at, self.how);
        self.keep(|place| {
            place.how = how;
            place.at.0 = 0.0;
        });
        was != (self.at, self.how)
    }

    /// Larger by so many steps, or smaller if it is less than 0, around what is there or in the middle. False if that is no
    /// other size.
    pub fn step(&mut self, steps: f64, at: Option<(f64, f64)>) -> bool {
        let mut scale = self.scale();
        let mut left = steps.abs();
        while left > 0.0 {
            let next = scale * STEP.powf(left.min(1.0) * steps.signum());
            // Never past 100 % without a stop there.
            let passes = (scale - 1.0) * (next - 1.0) < 0.0 && (scale - 1.0).abs() > 1e-6;
            scale = if passes || (next - 1.0).abs() < 1e-6 {
                1.0
            } else {
                next
            };
            left -= 1.0;
        }
        self.set(scale, at)
    }

    /// So many times as large, as two fingers have it.
    pub fn times(&mut self, times: f64, at: (f64, f64)) -> bool {
        self.set(self.scale() * times, Some(at))
    }

    pub fn set(&mut self, scale: f64, at: Option<(f64, f64)>) -> bool {
        let is = self.scale();
        if !scale.is_finite() || self.pages.is_empty() {
            return false;
        }
        // One that fits may be smaller than all others. To make it smaller still does not make it larger.
        if is < LEAST && scale <= is {
            return false;
        }
        let scale = scale.clamp(LEAST, MOST);
        let was = (self.at, self.how);
        let (x, y) = at.unwrap_or((self.room.0 / 2.0, self.room.1 / 2.0));
        // What of which page is there: beside it, or between two, as much beside it as before.
        let below = self.tops.partition_point(|top| *top <= self.at.1 + y);
        let page = below.clamp(1, self.pages.len()) - 1;
        let (w, h) = self.size(page);
        let left = (self.room.0 - f64::from(w)) / 2.0 - self.at.0;
        let part = (
            (x - left) / f64::from(w),
            (self.at.1 + y - self.tops[page]) / f64::from(h),
        );
        self.how = How::At(scale);
        self.measure(0);
        let (w, h) = self.size(page);
        self.at = (
            (self.room.0 - f64::from(w)) / 2.0 - (x - part.0 * f64::from(w)),
            self.tops[page] + part.1 * f64::from(h) - y,
        );
        self.settle();
        was != (self.at, self.how)
    }

    /// As it is written: 12.5 is 12.5 %.
    pub fn percent(&self) -> String {
        let percent = self.scale() * 100.0;
        if percent >= 10.0 {
            return format!("{}%", percent.round());
        }
        let short = format!("{percent:.1}");
        format!("{}%", short.trim_end_matches('0').trim_end_matches('.'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A4: (f64, f64) = (600.0, 800.0);

    /// In a room of 800 by 600.
    fn place(pages: &[(f64, f64)]) -> Place {
        let mut place = Place::default();
        place.add(pages.iter().copied());
        place.set_room((800, 600), 1.0);
        place
    }

    #[test]
    fn each_page_is_as_wide_as_the_room_and_nothing_moves_when_one_gets_there() {
        let mut place = place(&[A4, (800.0, 600.0), (100.0, 100.0), (7_200.0, 900.0), A4]);
        let sizes: Vec<_> = (0..5).map(|n| place.size(n)).collect();
        assert_eq!(sizes[..2], [(800, 1_067), (800, 600)]);
        assert_eq!(sizes[2..4], [(800, 800), (800, 100)]);
        assert_eq!((place.percent(), place.corner(0)), ("100%".into(), (0, 0)));
        for (n, size) in sizes.iter().enumerate().skip(1) {
            assert!(place.go(n));
            assert_eq!(place.corner(n), (0, 0), "{n}");
            assert_eq!(place.size(n), *size);
        }
        assert!(!place.next(), "there is none");
        assert!(place.before());
        // Most is seen of the one after it, unless that is not there.
        assert_eq!((place.corner(3).1, place.current()), (0, 4));
        place.set_room((800, 105), 1.0);
        assert!(place.go(3) && place.current() == 3);
        // As small as it takes, though nobody can make it so small.
        assert_eq!(place.percent(), "8.3%");
        assert!(!place.step(-1.0, None));
        assert!(place.step(1.0, None));
        assert_eq!(place.scale(), LEAST);
        // One that would have to be larger than any is in the middle.
        let mut tiny = Place::default();
        tiny.add([(10.0, 10.0), A4]);
        tiny.set_room((800, 600), 1.0);
        assert_eq!((tiny.size(0), tiny.corner(0)), ((107, 107), (346, 0)));
        assert_eq!(tiny.scale(), 1.0, "most is seen of the other one");
    }

    #[test]
    fn the_current_page_is_the_one_most_is_seen_of_and_of_two_the_first() {
        let mut place = place(&[A4; 4]);
        assert_eq!((place.seen(), place.current()), (0..1, 0));
        // Below its edge there is a gap of twelve, and then the next one.
        place.by(0.0, 1_067.0 - 294.0);
        assert_eq!((place.seen(), place.current()), (0..2, 0));
        place.by(0.0, 1.0);
        assert_eq!(place.current(), 1);
        place.fit(How::Whole);
        assert_eq!((place.current(), place.corner(1)), (1, (175, 0)));
        assert_eq!(place.size(1), (450, 600));
    }

    #[test]
    fn a_narrow_page_is_seen_also_from_the_side_of_a_wide_one() {
        let mut place = place(&[(5_000.0, 300.0), (200.0, 100.0), (5_000.0, 300.0)]);
        place.set(1.0, None);
        place.by(9_000.0, 0.0);
        assert!(place.part(1).is_none());
        assert!(place.go(1));
        assert_eq!(place.corner(1), (266, 0));
        assert!(place.seen().contains(&2), "the wide one is seen as well");
    }

    #[test]
    fn every_page_can_be_gone_to_however_small() {
        let small = [(100.0, 100.0), (100.0, 100.0), (300.0, 200.0), (90.0, 60.0)];
        let mut place = place(&small);
        assert!(place.set(0.25, None));
        assert!(!place.set(0.25, None));
        assert_eq!(place.seen(), 0..4);
        for n in 0..4 {
            place.go(n);
            assert_eq!(place.corner(n).1, 0);
        }
        assert_eq!(place.current(), 3);
        assert!(!place.by(0.0, 1.0), "it is alone there");
        // From where the largest one is seen best, on and on up to the first.
        place.go(1);
        assert_eq!(place.current(), 2);
        assert!(place.before());
        assert_eq!(place.corner(0).1, 0);
        assert!(!place.before());
        // One that is all there is, is in the middle.
        let mut one = Place::default();
        one.add([A4]);
        one.set_room((800, 600), 1.0);
        one.set(0.25, None);
        assert_eq!((one.corner(0), one.bar()), ((300, 166), None));
    }

    #[test]
    fn a_step_is_a_quarter_more_and_stops_at_100_percent_and_at_the_ends() {
        let mut place = place(&[(610.0, 800.0); 3]);
        let (mut seen, mut last) = (vec![], place.scale());
        assert!(last < 1.0);
        while place.step(1.0, None) {
            let times = place.scale() / last;
            last = place.scale();
            let stops = last == 1.0 || last == MOST;
            assert!((times - STEP).abs() < 1e-9 || stops && times < STEP);
            seen.push(last);
        }
        assert!(seen.contains(&1.0) && last == MOST);
        while place.step(-1.0, None) {
            let times = last / place.scale();
            last = place.scale();
            let stops = last == 1.0 || last == LEAST;
            assert!((times - STEP).abs() < 1e-9 || stops && times < STEP);
        }
        assert_eq!((last, place.percent()), (LEAST, "25%".into()));
        assert!(place.times(1e9, (0.0, 0.0)));
        assert_eq!(place.percent(), "800%");
        assert!(!place.times(f64::NAN, (0.0, 0.0)));
    }

    #[test]
    fn what_is_under_the_mouse_stays_there_when_it_grows() {
        let mut place = place(&[A4; 5]);
        place.go(2);
        place.by(0.0, 300.0);
        let at = (200.0, 450.0);
        let under = |place: &Place| {
            let ((x, y), (w, h)) = (place.corner(2), place.size(2));
            let part = |at: f64, corner: i64, side: u32| (at - corner as f64) / f64::from(side);
            (part(at.0, x, w), part(at.1, y, h))
        };
        let was = under(&place);
        for steps in [1.0, 1.0, 0.3, -0.6, 4.0] {
            place.step(steps, Some(at));
            let now = under(&place);
            assert!((now.0 - was.0).abs() < 2e-3 && (now.1 - was.1).abs() < 2e-3);
        }
        // To the sides it goes only as far as there is something.
        assert!(place.by(1e9, 0.0));
        let right = place.corner(2).0 + i64::from(place.size(2).0);
        assert_eq!(right, 800);
        place.fit(How::Width);
        assert_eq!((place.corner(2).0, place.current()), (0, 2));
        assert!(!place.by(5.0, 0.0));
    }

    #[test]
    fn another_window_shows_the_same_page_and_the_same_size_unless_it_fits() {
        for how in [How::Width, How::Whole, How::At(0.7), How::At(3.0)] {
            for down in [0.0, 200.0, 760.0, 800.0] {
                let mut place = place(&[A4, (900.0, 700.0), A4, A4]);
                place.fit(how);
                place.go(1);
                place.by(0.0, down);
                let (page, scale) = (place.current(), place.scale());
                for (room, unit) in [
                    ((400, 600), 1.0),
                    ((1_600, 700), 1.5),
                    ((300, 200), 1.0),
                    ((800, 600), 1.0),
                ] {
                    assert!(place.set_room(room, unit));
                    assert_eq!(place.current(), page, "{how:?} {down} {room:?}");
                    if let How::At(is) = how {
                        assert_eq!((place.scale(), scale), (is, is));
                    }
                    if how == How::Width {
                        assert_eq!(place.size(page).0, room.0);
                    }
                    if how == How::Whole {
                        let part = place.part(page).unwrap();
                        assert_eq!(part.area, place.size(page));
                    }
                }
            }
        }
        let mut place = place(&[A4; 3]);
        assert!(!place.set_room((800, 600), 1.0));
        // At the top of a page it stays there.
        place.go(1);
        place.set_room((500, 700), 1.0);
        assert_eq!(place.corner(1), (0, 0));
    }

    #[test]
    fn more_pages_move_nothing_and_the_bar_says_where_one_is() {
        let mut place = place(&[A4; 2]);
        place.by(0.0, 700.0);
        let was = place.corner(0);
        place.add([A4; 3]);
        assert_eq!((place.corner(0), place.count()), (was, 5));
        assert!(place.go_part(1.0));
        assert_eq!((place.current(), place.bar().unwrap().0), (4, 1.0));
        assert!(place.go_part(-3.0));
        assert_eq!(place.bar().unwrap().0, 0.0);
        // Where another one with the same pages was.
        place.go(3);
        place.by(0.0, 100.0);
        let (page, part) = place.now();
        let mut again = self::place(&[A4; 5]);
        again.restore(How::At(2.0), page, part);
        assert_eq!((again.current(), again.how()), (3, How::At(2.0)));
        assert!((again.now().1 - part).abs() < 1e-3);
        again.restore(How::Width, 9, 0.0);
        assert_eq!(again.count(), 5);
        // Sizes that nobody could have.
        again.add([(f64::NAN, -1.0), (1e300, 1.0)]);
        assert!(again.size(6).1 >= 1);
        let empty = Place::default();
        assert_eq!(
            (empty.seen(), empty.current(), empty.bar()),
            (0..0, 0, None)
        );
    }
}

//! The pages as they are seen in the list beside them. Only those that are seen there are made, and little is kept of the
//! others: a file may have five thousand.

use std::collections::HashSet;
use std::ops::Range;

use crate::held::Piece;
use crate::part::Draw;

/// So many bytes of them are there at most.
const HOLD: u64 = 12 << 20;
/// None is wider or higher, in units.
const WIDE: f64 = 140.0;
const HIGH: f64 = 200.0;
/// With more dots than this for a unit nobody sees more of so small a page.
const DENSE: f64 = 2.0;

/// How large a page of so many points is seen there, in units.
pub(crate) fn fit((w, h): (f64, f64)) -> (f64, f64) {
    let by = (WIDE / w).min(HIGH / h);
    ((w * by).max(1.0), (h * by).max(1.0))
}

#[derive(Default)]
pub(crate) struct Thumbs {
    pieces: Vec<Piece>,
    seen: Range<usize>,
    scale: f64,
    /// Those that did not come.
    lost: HashSet<usize>,
}

impl Thumbs {
    /// Those are seen now, with so many dots for a unit. Whether that is news.
    pub fn see(&mut self, seen: Range<usize>, scale: f32) -> bool {
        let scale = f64::from(scale).min(DENSE);
        let is_same = self.seen == seen && (self.scale == scale || seen.is_empty());
        if seen.is_empty() {
            self.pieces = Vec::new();
        }
        (self.seen, self.scale) = (seen, scale);
        !is_same
    }

    /// As far as it is there, whatever its size.
    pub fn of(&self, page: usize) -> Option<&Piece> {
        self.pieces.iter().find(|p| p.draw.page as usize == page)
    }

    pub fn is_lost(&self, page: usize) -> bool {
        self.lost.contains(&page)
    }

    fn draw(&self, page: usize, size: (f64, f64)) -> Draw {
        let (w, h) = fit(size);
        let dots = |n: f64| (n * self.scale).round().max(1.0) as u32;
        Draw::all(page as u32, (dots(w), dots(h)))
    }

    /// What is to be made: first the page one is at. `size` knows how many points those have that can be made.
    pub fn wants(&self, now: usize, size: impl Fn(usize) -> Option<(f64, f64)>) -> Vec<Draw> {
        let first = Some(now).filter(|now| self.seen.contains(now));
        let pages = first
            .into_iter()
            .chain(self.seen.clone().filter(|p| *p != now));
        pages
            .filter(|page| !self.is_lost(*page))
            .filter_map(|page| Some(self.draw(page, size(page)?)))
            .filter(|draw| !self.pieces.iter().any(|p| p.draw == *draw))
            .collect()
    }

    pub fn add(&mut self, piece: Piece) {
        // Nobody sees them any more.
        if self.seen.is_empty() {
            return;
        }
        self.pieces.retain(|p| p.draw.page != piece.draw.page);
        self.pieces.push(piece);
        while self.bytes() > HOLD {
            let far = |p: &Piece| {
                let page = p.draw.page as usize;
                let above = self.seen.start.saturating_sub(page);
                above.max((page + 1).saturating_sub(self.seen.end))
            };
            let farthest = self.pieces.iter().map(far).enumerate();
            match farthest.max_by_key(|(_, far)| *far) {
                Some((n, far)) if far > 0 => drop(self.pieces.swap_remove(n)),
                _ => break,
            }
        }
    }

    pub fn fail(&mut self, page: usize) {
        self.lost.insert(page);
    }

    pub fn clear(&mut self) {
        self.pieces = Vec::new();
    }

    pub fn bytes(&self) -> u64 {
        self.pieces.iter().map(Piece::bytes).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(thumbs: &mut Thumbs, now: usize) -> Vec<u32> {
        let wants = thumbs.wants(now, |_| Some((595.0, 842.0)));
        for draw in &wants {
            assert!(draw.is_fair());
            thumbs.add(Piece {
                draw: *draw,
                rows: Vec::new(),
            });
        }
        wants.iter().map(|d| d.page).collect()
    }

    #[test]
    fn only_those_that_are_seen_are_made_and_few_are_kept() {
        let mut thumbs = Thumbs::default();
        assert_eq!(made(&mut thumbs, 0), [0; 0], "the list is closed");
        assert!(thumbs.see(10..14, 1.5) && !thumbs.see(10..14, 1.5));
        assert_eq!(made(&mut thumbs, 12), [12, 10, 11, 13]);
        assert_eq!(made(&mut thumbs, 11), [0; 0]);
        // The one that is seen in the content is not among them.
        thumbs.see(12..16, 1.5);
        assert_eq!(made(&mut thumbs, 90), [14, 15]);
        // On a screen with more dots what is there is seen until the new ones are.
        thumbs.see(12..16, 9.0);
        assert!(thumbs.of(12).is_some());
        assert_eq!(made(&mut thumbs, 12), [12, 13, 14, 15]);
        let size = thumbs.of(12).unwrap().draw.size;
        assert_eq!(size, (280, 396), "it is not seen better than that");
        // From one end to the other.
        for from in (0..5_000).step_by(4) {
            thumbs.see(from..from + 8, 2.0);
            made(&mut thumbs, from);
            assert!(thumbs.bytes() <= HOLD);
            assert!((from..from + 8).all(|page| thumbs.of(page).is_some()));
        }
        assert!(thumbs.of(0).is_none() && thumbs.of(4_990).is_some());
        // Nothing is left of them once it is closed, and what comes late is not kept.
        let late = thumbs.pieces.pop().unwrap();
        thumbs.see(0..0, 1.0);
        thumbs.add(late);
        assert_eq!(thumbs.bytes(), 0);
    }

    #[test]
    fn one_that_did_not_come_is_not_asked_for_again() {
        let mut thumbs = Thumbs::default();
        thumbs.see(0..3, 1.0);
        thumbs.fail(1);
        assert_eq!(made(&mut thumbs, 0), [0, 2]);
        let none = thumbs.wants(0, |_| None);
        assert!(none.is_empty() && thumbs.is_lost(1));
    }

    #[test]
    fn a_page_of_any_shape_has_its_shape_there() {
        assert_eq!(fit((595.0, 842.0)).0.round(), 140.0);
        assert_eq!(fit((100.0, 400.0)), (50.0, 200.0));
        assert_eq!(fit((400.0, 100.0)), (140.0, 35.0));
        assert_eq!(fit((14_400.0, 1.0)), (140.0, 1.0));
        assert_eq!(fit((1.0, 14_400.0)), (1.0, 200.0));
    }
}

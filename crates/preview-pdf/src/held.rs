//! Which parts of the pages are there, and which are to be made next: first what is seen, then the rest of the page one is
//! at, then the ones beside it. What is far away is let go of, so it does not matter how many pages somebody looked at.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use safe_read::Failed;

use crate::part::{Draw, Lost, DOTS, WIDE};
use crate::place::{Part, Place};

/// So many bytes of pages are there at most. Whoever makes them has the rest of the memory there may be.
const HOLD: u64 = 96 << 20;
/// A page with more dots is not made at once: what is seen of it comes first.
const FEW: u64 = 6_000_000;
/// Up to [`DOTS`] all of it is made, in strips of so many: whoever makes one has it twice for a moment.
const STRIP: u64 = 4_000_000;
/// Beside what is seen as much more is made as there is room for in this.
const PART: u64 = 8_000_000;
/// A page that is never made as a whole is there this large, so that something is seen before it is clear.
const SMALL: f64 = 1_000_000.0;

/// Why a page is not seen, and will not be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Not {
    Lost(Lost),
    Failed(Failed),
}

pub(crate) struct Piece {
    pub draw: Draw,
    /// Its dots, some rows in each.
    pub rows: Vec<Arc<[u8]>>,
}

fn bytes(draw: &Draw) -> u64 {
    u64::from(draw.area.0) * u64::from(draw.area.1) * 4
}

fn dots(size: (u32, u32)) -> u64 {
    u64::from(size.0) * u64::from(size.1)
}

fn has(draw: &Draw, size: (u32, u32), part: &Part) -> bool {
    let side = |at: u32, length: u32, from: u32, all: u32| at <= from && from + all <= at + length;
    draw.size == size
        && side(draw.at.0, draw.area.0, part.at.0, part.area.0)
        && side(draw.at.1, draw.area.1, part.at.1, part.area.1)
}

impl Piece {
    /// None if there are not as many dots as there have to be.
    pub fn new(draw: Draw, rows: Vec<Arc<[u8]>>) -> Option<Piece> {
        let row = draw.area.0 as usize * 4;
        let are_rows = row > 0 && rows.iter().all(|r| r.len() % row == 0);
        let all: usize = rows.iter().map(|r| r.len()).sum();
        (are_rows && all as u64 == bytes(&draw)).then_some(Piece { draw, rows })
    }

    pub fn is_whole(&self) -> bool {
        self.draw.area == self.draw.size
    }
}

#[derive(Default)]
pub(crate) struct Held {
    pieces: Vec<Piece>,
    /// What cannot be seen, and from which width on. None: not at all.
    lost: HashMap<u32, (Not, Option<u32>)>,
    /// Those that could be seen once.
    were: HashSet<u32>,
    /// What did not come though something of the page did: it is not asked for again.
    less: HashSet<(u32, (u32, u32))>,
    /// Those that took too much memory while others were there. They get one more try with nothing beside them.
    alone: HashSet<u32>,
}

impl Held {
    /// What of that page there is to draw, what is clear last.
    pub fn of(&self, page: usize, size: (u32, u32)) -> Vec<&Piece> {
        let of = |p: &&Piece| p.draw.page as usize == page;
        let mut all: Vec<_> = self.pieces.iter().filter(of).collect();
        all.sort_by_key(|p| (p.draw.size == size, !p.is_whole()));
        all
    }

    /// Whether all of that part is there, and clear.
    pub fn is_clear(&self, page: usize, size: (u32, u32), part: &Part) -> bool {
        let is_it = |p: &Piece| p.draw.page as usize == page && has(&p.draw, size, part);
        let mut strips = strips(page as u32, size)
            .filter(|s| is_in(s, size, part))
            .peekable();
        self.pieces.iter().any(is_it)
            || strips.peek().is_some() && strips.all(|strip| self.is_there(&strip))
    }

    fn is_there(&self, draw: &Draw) -> bool {
        self.pieces.iter().any(|p| p.draw == *draw)
    }

    pub fn not(&self, page: usize, size: (u32, u32)) -> Option<Not> {
        let (not, from) = self.lost.get(&(page as u32))?;
        from.is_none_or(|from| size.0 >= from).then_some(*not)
    }

    /// `asked` is what is waited for already.
    pub fn wants(
        &self,
        place: &Place,
        is_there: impl Fn(usize) -> bool,
        asked: &[Draw],
    ) -> Vec<Draw> {
        let (seen, current) = (place.seen(), place.current());
        let may = |page: &usize| is_there(*page) && self.not(*page, place.size(*page)).is_none();
        let first = [current].into_iter().filter(|c| seen.contains(c));
        let pages = first.chain(seen.clone().filter(|p| *p != current));
        let mut all = Vec::new();
        for page in pages.clone().filter(may) {
            let (size, Some(part)) = (place.size(page), place.part(page)) else {
                continue;
            };
            if self.is_clear(page, size, &part) {
                continue;
            }
            let is_it = |d: &&Draw| d.page as usize == page && has(d, size, &part);
            let mut draws: Vec<_> = strips(page as u32, size)
                .filter(|s| is_in(s, size, &part) && !self.is_there(s))
                .collect();
            if draws.is_empty() {
                let draw = asked.iter().find(is_it).copied();
                draws.push(draw.unwrap_or_else(|| first_of(page as u32, size, &part)));
            }
            if self.alone.contains(&(page as u32)) {
                draws.truncate(1);
                return draws;
            }
            all.extend(draws);
        }
        if !all.is_empty() {
            return all;
        }
        // All that is seen is clear. What may be seen next is only worth it if there is room for it beside that.
        let near = |p: &&Piece| seen.contains(&(p.draw.page as usize));
        let there: u64 = self
            .pieces
            .iter()
            .filter(near)
            .map(|p| bytes(&p.draw))
            .sum();
        let fits = |d: &Draw| there + bytes(d) <= HOLD;
        let is_new = |d: &Draw| !self.is_there(d) && !self.less.contains(&(d.page, d.size));
        let mut rest = pages.clone().filter(may).filter_map(|page| {
            let size = place.size(page);
            let missing = strips(page as u32, size).find(|s| !self.is_there(s));
            if let Some(strip) = missing.filter(fits) {
                return Some(strip);
            }
            if missing.is_none() && dots(size) <= DOTS && size.0 <= WIDE {
                return Some(Draw::all(page as u32, size)).filter(|d| dots(d.size) <= FEW);
            }
            let is_whole = |p: &&Piece| p.draw.page as usize == page && p.is_whole();
            let has_any = self.pieces.iter().any(|p| is_whole(&p));
            (!has_any).then(|| Draw::all(page as u32, small(place.size(page))))
        });
        if let Some(draw) = rest.find(is_new) {
            return vec![draw];
        }
        let beside = [
            Some(seen.end),
            seen.start.checked_sub(1),
            Some(seen.end + 1),
        ];
        let beside = beside.into_iter().flatten().filter(|p| *p < place.count());
        let mut left = HOLD.saturating_sub(there);
        beside
            .filter(may)
            .filter(|p| dots(place.size(*p)) <= FEW && !self.alone.contains(&(*p as u32)))
            .map(|page| Draw::all(page as u32, place.size(page)))
            .take_while(|draw| {
                left = left.saturating_sub(bytes(draw));
                left > 0
            })
            .filter(is_new)
            .collect()
    }

    /// Lets go of what is far from what is seen until there is room for that.
    pub fn make_room(&mut self, place: &Place, all: &[Draw]) {
        let is_new = |d: &&Draw| !self.pieces.iter().any(|p| p.draw == **d);
        let more: u64 = all.iter().filter(is_new).map(bytes).sum();
        let seen = place.seen();
        let is_alone = all.iter().any(|d| self.alone.contains(&d.page));
        let most = if is_alone {
            0
        } else {
            HOLD.saturating_sub(more)
        };
        while self.bytes() > most {
            let far = |p: &Piece| match far(p.draw.page as usize, &seen) {
                0 => usize::from(!is_seen(&p.draw, place)),
                far => far + 1,
            };
            let last = (0..self.pieces.len()).max_by_key(|n| far(&self.pieces[*n]));
            match last.filter(|n| far(&self.pieces[*n]) > 0) {
                Some(n) => drop(self.pieces.swap_remove(n)),
                None => break,
            }
        }
    }

    pub fn bytes(&self) -> u64 {
        self.pieces.iter().map(|p| bytes(&p.draw)).sum()
    }

    /// It came.
    pub fn add(&mut self, piece: Piece, place: &Place) {
        let new = &piece.draw;
        self.were.insert(new.page);
        self.alone.remove(&new.page);
        let page = new.page as usize;
        let size = (page < place.count()).then(|| place.size(page));
        let is_now = |p: &Piece| Some(p.draw.size) == size;
        // What is there of the whole page is seen until all is clear, and is behind what is. What comes for another size than
        // it has by now takes nothing away.
        let stays = |p: &Piece| is_now(p) && !is_now(&piece) || p.is_whole() && !piece.is_whole();
        let is_strip = size.is_some_and(|size| strips(new.page, size).any(|s| s == *new));
        let number = new.page;
        if !is_strip {
            self.pieces.retain(|p| p.draw.page != number || stays(p));
        }
        self.pieces.push(piece);
        // What was there before all of what is seen came is seen through the gaps.
        let part = place.part(page).filter(|_| is_strip).zip(size);
        if part.is_some_and(|(part, size)| self.is_clear(page, size, &part)) {
            let is_all = size.is_some_and(|size| strips(number, size).all(|s| self.is_there(&s)));
            let stays = |p: &Piece| match Some(p.draw.size) == size {
                true => strips(number, p.draw.size).any(|s| s == p.draw),
                false => p.is_whole() && !is_all,
            };
            self.pieces.retain(|p| p.draw.page != number || stays(p));
        }
    }

    /// It will not come. Whether anything looks different for that.
    pub fn fail(&mut self, draw: &Draw, not: Not, place: &Place) -> bool {
        let page = draw.page as usize;
        if let Not::Failed(failed) = not {
            let part = (page < place.count()).then(|| place.part(page)).flatten();
            if part.is_some_and(|part| self.is_clear(page, place.size(page), &part)) {
                self.less.insert((draw.page, draw.size));
                return false;
            }
            if failed == Failed::Memory && self.alone.insert(draw.page) {
                return false;
            }
        }
        self.alone.remove(&draw.page);
        let was = self.were.contains(&draw.page) && matches!(not, Not::Failed(_));
        self.lost
            .insert(draw.page, (not, was.then_some(draw.size.0)));
        true
    }
}

fn far(page: usize, seen: &Range<usize>) -> usize {
    seen.start.saturating_sub(page) + (page + 1).saturating_sub(seen.end)
}

/// All of a page that is made in strips, from the top. None of one that is made at once, or never as a whole.
fn strips(page: u32, size: (u32, u32)) -> impl Iterator<Item = Draw> {
    let is_so = size.0 <= WIDE && (FEW + 1..=DOTS).contains(&dots(size));
    let high = (STRIP / u64::from(size.0.max(1))).max(1) as u32;
    let count = if is_so { size.1.div_ceil(high) } else { 0 };
    (0..count).map(move |n| Draw {
        page,
        size,
        at: (0, n * high),
        area: (size.0, high.min(size.1 - n * high)),
    })
}

/// Whether anything of that part of a page as large as `size` is in what is made of it, whatever its size is there.
fn is_in(draw: &Draw, size: (u32, u32), part: &Part) -> bool {
    let side = |at: u32, length: u32, all: u32, from: u32, long: u32, now: u32| {
        let by = f64::from(now) / f64::from(all);
        f64::from(at) * by < f64::from(from + long) && f64::from(at + length) * by > f64::from(from)
    };
    let of = draw.size;
    side(draw.at.0, draw.area.0, of.0, part.at.0, part.area.0, size.0)
        && side(draw.at.1, draw.area.1, of.1, part.at.1, part.area.1, size.1)
}

fn is_seen(draw: &Draw, place: &Place) -> bool {
    let page = draw.page as usize;
    place
        .part(page)
        .is_some_and(|part| is_in(draw, place.size(page), &part))
}

/// All of a page, or as much around what is seen as is made soon.
fn first_of(page: u32, size: (u32, u32), part: &Part) -> Draw {
    let all = Draw::all(page, size);
    if dots(size) <= FEW && size.0 <= WIDE {
        return all;
    }
    let (w, h) = (f64::from(part.area.0), f64::from(part.area.1));
    // Half as much on each side, or less.
    let more = (PART as f64 / (w * h)).sqrt().clamp(1.0, 2.0);
    let side = |at: u32, length: u32, all: u32, most: u32| {
        let beside = (f64::from(length) * (more - 1.0) / 2.0) as u32;
        let from = at.saturating_sub(beside);
        let to = (at + length).saturating_add(beside).min(all);
        (from, (to - from).min(most))
    };
    let (x, w) = side(part.at.0, part.area.0, size.0, WIDE);
    let (y, h) = side(part.at.1, part.area.1, size.1, (DOTS / u64::from(w)) as u32);
    Draw {
        page,
        size,
        at: (x, y),
        area: (w, h),
    }
}

/// So large that it is soon made.
fn small(size: (u32, u32)) -> (u32, u32) {
    let by = (SMALL / dots(size) as f64).sqrt().min(1.0);
    let side = |n: u32| ((f64::from(n) * by) as u32).clamp(1, WIDE);
    (side(size.0), side(size.1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::How;

    fn place(count: usize, room: (u32, u32)) -> Place {
        let mut place = Place::default();
        place.add(vec![(600.0, 800.0); count]);
        place.set_room(room, 1.0);
        place
    }

    /// No test needs so many dots: those there are have the length and nothing in them.
    fn piece(draw: Draw) -> Piece {
        Piece {
            draw,
            rows: Vec::new(),
        }
    }

    /// Makes all that is wanted, one after another, and says what that was.
    fn all(held: &mut Held, place: &Place) -> Vec<Draw> {
        let mut made = Vec::new();
        loop {
            let wants = held.wants(place, |_| true, &[]);
            held.make_room(place, &wants);
            let Some(next) = wants.first() else {
                return made;
            };
            assert!(next.is_fair() && !made.contains(next), "{next:?}");
            made.push(*next);
            held.add(piece(*next), place);
            assert!(held.bytes() <= HOLD);
        }
    }

    #[test]
    fn what_is_seen_comes_first_and_then_what_is_beside_it() {
        let mut place = place(9, (600, 800));
        place.go(4);
        place.by(0.0, -100.0);
        let mut held = Held::default();
        let pages: Vec<_> = all(&mut held, &place).iter().map(|d| d.page).collect();
        assert_eq!(pages, [4, 3, 5, 2, 6]);
        place.go(8);
        assert_eq!(all(&mut held, &place).len(), 2, "8 and 7");
        assert!(held.of(4, (600, 800)).len() == 1, "there is room still");
        // Larger: what was there is seen until it is made.
        place.set(1.5, None);
        assert_eq!(held.of(8, place.size(8))[0].draw.size, (600, 800));
        assert_eq!(held.wants(&place, |_| true, &[])[0].size, (1_200, 1_600));
        let none = held.wants(&place, |page| page != 8, &[]);
        assert!(none.iter().all(|d| d.page != 8), "{none:?}");
    }

    #[test]
    fn of_a_large_page_first_what_is_seen_and_then_all_of_it_if_that_may_be() {
        let mut place = place(3, (1_000, 700));
        let mut held = Held::default();
        all(&mut held, &place);
        place.go(1);
        place.set(4.0, None);
        let size = place.size(1);
        assert_eq!(size, (3_200, 4_267));
        place.go(1);
        place.by(0.0, 1_000.0);
        // It is in four strips, and two of them are seen.
        let two = held.wants(&place, |_| true, &[]);
        assert_eq!(two.iter().map(|d| d.at.1).collect::<Vec<_>>(), [0, 1_250]);
        held.add(piece(two[0]), &place);
        assert_eq!(
            held.of(1, size).len(),
            2,
            "the small one is seen in the gap"
        );
        assert!(!held.is_clear(1, size, &place.part(1).unwrap()));
        assert_eq!(held.wants(&place, |_| true, &two), two[1..]);
        all(&mut held, &place);
        let of = held.of(1, size);
        assert_eq!((of.len(), of[0].draw.size), (4, size), "that is all of it");
        let there: u32 = of.iter().map(|p| p.draw.area.1).sum();
        assert_eq!(there, size.1);
        // Then nothing is made when one goes about in it.
        place.by(300.0, 900.0);
        assert_eq!(held.wants(&place, |_| true, &[]), []);
        // Larger: what is seen of the old ones is there until the new ones are.
        place.set(4.4, None);
        let more = held.wants(&place, |_| true, &[]);
        held.make_room(&place, &more);
        assert!(held
            .of(1, place.size(1))
            .iter()
            .all(|p| p.draw.size == size));
        held.add(piece(more[0]), &place);
        assert!(more.len() < 2 || held.of(1, place.size(1))[0].draw.size == size);
        all(&mut held, &place);
        assert!(held.pieces.iter().all(|p| p.draw.size != size));
        assert!(held.bytes() <= HOLD);

        // One more of the old ones came late.
        let now: Vec<_> = held.pieces.iter().map(|p| p.draw).collect();
        held.add(piece(two[0]), &place);
        assert!(now.iter().all(|d| held.is_there(d)));

        // Too large as a whole: a small one is behind what is seen.
        place.set(8.0, None);
        assert!(!Draw::all(1, place.size(1)).is_fair());
        let seen = held.wants(&place, |_| true, &[]);
        assert_eq!((seen.len(), seen[0].size), (1, (6_400, 8_533)));
        // A little further on it is still that one that is waited for.
        place.by(40.0, 40.0);
        assert_eq!(held.wants(&place, |_| true, &seen), seen);
        held.add(piece(seen[0]), &place);
        assert_eq!(held.of(1, place.size(1)).len(), 1);
        let mut fresh = Held::default();
        let made = all(&mut fresh, &place);
        assert_eq!((made.len(), made[1].area == made[1].size), (2, true));
        assert!(dots(made[1].size) <= SMALL as u64);
        // Not even what is seen may be more than is made at once.
        let mut wall = self::place(1, (9_000, 6_000));
        wall.set(8.0, None);
        assert!(held.wants(&wall, |_| true, &[])[0].is_fair());
    }

    #[test]
    fn nothing_is_kept_of_what_is_far_away_and_much_is_never_there() {
        let mut place = place(1_000, (1_900, 1_000));
        let mut held = Held::default();
        for page in (0..1_000).step_by(3) {
            place.go(page);
            all(&mut held, &place);
        }
        assert!(held.of(0, place.size(0)).is_empty());
        assert!(held.bytes() > HOLD / 2);
        place.fit(How::Whole);
        all(&mut held, &place);
        assert!(held.bytes() <= HOLD);
    }

    #[test]
    fn a_page_that_fails_is_only_lost_when_nothing_of_it_can_be_seen() {
        let mut place = place(3, (600, 800));
        let mut held = Held::default();
        let first = held.wants(&place, |_| true, &[])[0];
        // Too much memory: once more, with nothing else there.
        held.add(piece(Draw::all(1, (600, 800))), &place);
        let much = Not::Failed(Failed::Memory);
        assert!(!held.fail(&first, much, &place));
        let again = held.wants(&place, |_| true, &[]);
        assert_eq!(again, [first]);
        held.make_room(&place, &again);
        assert_eq!(held.bytes(), 0);
        assert!(held.fail(&first, much, &place));
        assert_eq!(held.not(0, (600, 800)), Some(much));
        assert_eq!(held.not(0, (1, 1)), Some(much), "whatever its size");
        assert!(held
            .wants(&place, |_| true, &[])
            .iter()
            .all(|d| d.page != 0));

        // One that was seen is there still when it is smaller again.
        place.go(1);
        all(&mut held, &place);
        place.set(2.0, None);
        let late = Not::Failed(Failed::Late);
        let large = held.wants(&place, |_| true, &[])[0];
        assert!(held.fail(&large, late, &place));
        assert_eq!(held.not(1, place.size(1)), Some(late));
        assert_eq!(held.not(1, (600, 800)), None);

        // What is seen of it is there: the rest is not asked for again.
        let mut place = self::place(1, (600, 800));
        place.set(4.0, None);
        let mut held = Held::default();
        let seen = held.wants(&place, |_| true, &[]);
        let part = seen[0];
        seen.into_iter().for_each(|d| held.add(piece(d), &place));
        let whole = held.wants(&place, |_| true, &[])[0];
        assert!(!held.fail(&whole, late, &place));
        assert_eq!(held.not(0, place.size(0)), None);
        let less = held.wants(&place, |_| true, &[]);
        assert!(less.iter().all(|d| *d != whole), "{less:?}");
        let damaged = Not::Lost(Lost::Damaged);
        assert!(held.fail(&part, damaged, &place));
        assert_eq!(held.not(0, (1, 1)), Some(damaged));
    }

    #[test]
    fn only_as_many_dots_as_there_have_to_be_are_a_piece() {
        let draw = Draw::all(0, (2, 3));
        let rows = |n: usize| Arc::<[u8]>::from(vec![0; n * 8]);
        assert!(Piece::new(draw, vec![rows(1), rows(2)]).is_some());
        assert!(Piece::new(draw, vec![rows(2)]).is_none());
        assert!(Piece::new(draw, vec![vec![0; 12].into(), vec![0; 12].into()]).is_none());
        assert!(Piece::new(Draw::all(0, (0, 0)), vec![]).is_none());
    }
}

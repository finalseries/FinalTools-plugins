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
/// What is seen takes no more of that, so that there is room for something behind it.
const SEEN: u64 = 80 << 20;
/// A page with more dots is not made at once: what is seen of it comes first.
const FEW: u64 = 6_000_000;
/// Up to [`DOTS`] all of it is made, in strips of so many: whoever makes one has it twice for a moment.
const STRIP: u64 = 4_000_000;
/// Beside what is seen of any other as much more is made as there is room for in this.
const PART: u64 = 8_000_000;
/// The same for all pages together, when they would take too much otherwise.
const TIGHT: u64 = 12_000_000;
/// In a window with more dots than this what is seen is made a little smaller than it is.
const DENSE: u64 = 16_000_000;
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

    pub fn bytes(&self) -> u64 {
        bytes(&self.draw)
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

    /// Whether all that is seen of that page is there, as clear as it gets.
    pub fn is_clear(&self, page: usize, place: &Place) -> bool {
        let Some((size, part)) = aim(place, page) else {
            return true;
        };
        let is_it = |p: &Piece| p.draw.page as usize == page && has(&p.draw, size, &part);
        let mut strips = strips(page as u32, size)
            .filter(|s| is_in(s, size, &part))
            .peekable();
        self.pieces.iter().any(is_it)
            || strips.peek().is_some() && strips.all(|strip| self.is_there(&strip))
    }

    fn is_there(&self, draw: &Draw) -> bool {
        self.pieces.iter().any(|p| p.draw == *draw)
    }

    /// The parts of what is seen of a page of which nothing is there, however unclear. The largest is the first.
    pub fn gaps(&self, page: usize, place: &Place) -> Vec<Part> {
        let (size, Some(part)) = (place.size(page), place.part(page)) else {
            return Vec::new();
        };
        let cut = |from: f64, to: f64, at: u32, length: u32| {
            let side = |n: f64| (n.round() as u32).clamp(at, at + length);
            (side(from), side(to))
        };
        let side = |at: u32, length: u32, all: u32, now: u32| {
            let by = f64::from(now) / f64::from(all);
            (f64::from(at) * by, f64::from(at + length) * by)
        };
        let of = self.pieces.iter().filter(|p| p.draw.page as usize == page);
        let there: Vec<_> = of
            .map(|p| {
                let d = &p.draw;
                let (left, right) = side(d.at.0, d.area.0, d.size.0, size.0);
                let (top, under) = side(d.at.1, d.area.1, d.size.1, size.1);
                (
                    cut(left, right, part.at.0, part.area.0),
                    cut(top, under, part.at.1, part.area.1),
                )
            })
            .collect();
        let edges = |all: &mut Vec<u32>| {
            all.sort_unstable();
            all.dedup();
        };
        let mut xs = vec![part.at.0, part.at.0 + part.area.0];
        let mut ys = vec![part.at.1, part.at.1 + part.area.1];
        xs.extend(there.iter().flat_map(|((a, b), _)| [*a, *b]));
        ys.extend(there.iter().flat_map(|(_, (a, b))| [*a, *b]));
        edges(&mut xs);
        edges(&mut ys);
        let mut gaps: Vec<Part> = Vec::new();
        for y in ys.windows(2) {
            let mut from = None;
            for x in xs.windows(2) {
                let is_it = |((a, b), (c, d)): &((u32, u32), (u32, u32))| {
                    *a <= x[0] && x[1] <= *b && *c <= y[0] && y[1] <= *d
                };
                if !there.iter().any(is_it) {
                    from.get_or_insert(x[0]);
                    if x[1] < part.at.0 + part.area.0 {
                        continue;
                    }
                }
                let Some(left) = from.take() else { continue };
                let right = if there.iter().any(is_it) { x[0] } else { x[1] };
                let (at, area) = ((left, y[0]), (right - left, y[1] - y[0]));
                // One with that one right above it is the same.
                let above = gaps
                    .iter_mut()
                    .find(|g| (g.at.0, g.area.0) == (at.0, area.0) && g.at.1 + g.area.1 == at.1);
                match above {
                    Some(gap) => gap.area.1 += area.1,
                    None => gaps.push(Part { at, area }),
                }
            }
        }
        gaps.sort_by_key(|g| std::cmp::Reverse(dots(g.area)));
        gaps
    }

    pub fn not(&self, page: usize, size: (u32, u32)) -> Option<Not> {
        let (not, from) = self.lost.get(&(page as u32))?;
        from.is_none_or(|from| size.0 >= from).then_some(*not)
    }

    /// Whether one of these is to be made with nothing beside it.
    pub fn is_alone(&self, all: &[Draw]) -> bool {
        all.iter().any(|d| self.alone.contains(&d.page))
    }

    /// Those that are seen, from the one that is seen most of.
    fn pages(place: &Place) -> impl Iterator<Item = usize> + Clone {
        let (seen, current) = (place.seen(), place.current());
        let first = Some(current).filter(|c| seen.contains(c));
        first.into_iter().chain(seen.filter(move |p| *p != current))
    }

    /// What is seen and not there. `asked` is what is waited for already.
    pub fn needs(
        &self,
        place: &Place,
        is_there: impl Fn(usize) -> bool,
        asked: &[Draw],
    ) -> Vec<Draw> {
        let tight = tight(place);
        let may = |page: &usize| is_there(*page) && self.not(*page, place.size(*page)).is_none();
        let mut all = Vec::new();
        for page in Self::pages(place).filter(may) {
            let Some((size, part)) = aim(place, page) else {
                continue;
            };
            if self.is_clear(page, place) {
                continue;
            }
            let is_it = |d: &&Draw| d.page as usize == page && has(d, size, &part);
            let waits = asked.iter().find(is_it).copied();
            let mut draws: Vec<_> = strips(page as u32, size)
                .filter(|s| tight.is_none() && is_in(s, size, &part) && !self.is_there(s))
                .collect();
            if draws.is_empty() {
                let new = || match tight {
                    Some(more) => around(page as u32, size, &part, more),
                    None => first_of(page as u32, size, &part),
                };
                draws.push(waits.unwrap_or_else(new));
            }
            if self.alone.contains(&(page as u32)) {
                draws.truncate(1);
                return draws;
            }
            all.extend(draws);
        }
        all
    }

    /// Once all that is seen is clear: what may be seen next, if there is room for it beside that.
    pub fn likes(&self, place: &Place, is_there: impl Fn(usize) -> bool) -> Vec<Draw> {
        let (seen, tight) = (place.seen(), tight(place));
        let may = |page: &usize| is_there(*page) && self.not(*page, place.size(*page)).is_none();
        let near = |p: &&Piece| seen.contains(&(p.draw.page as usize));
        let there: u64 = self
            .pieces
            .iter()
            .filter(near)
            .map(|p| bytes(&p.draw))
            .sum();
        let fits = |d: &Draw| there + bytes(d) <= HOLD;
        let is_new = |d: &Draw| !self.is_there(d) && !self.less.contains(&(d.page, d.size));
        let mut rest = Self::pages(place).filter(may).filter_map(|page| {
            let size = size_of(place, page);
            let missing = strips(page as u32, size).find(|s| !self.is_there(s));
            if let Some(strip) = missing.filter(|s| tight.is_none() && fits(s)) {
                return Some(strip);
            }
            let is_whole = |p: &Piece| p.draw.page as usize == page && p.is_whole();
            let is_all =
                dots(size) <= DOTS && missing.is_none() && strips(0, size).next().is_some();
            if is_all || self.pieces.iter().any(is_whole) {
                return None;
            }
            Some(Draw::all(page as u32, small(size))).filter(fits)
        });
        if let Some(draw) = rest.find(is_new) {
            return vec![draw];
        }
        let beside = [
            Some(seen.end),
            seen.start.checked_sub(1),
            Some(seen.end + 1),
        ];
        let is_near = |p: &usize| tight.is_none() && *p < place.count();
        let beside = beside.into_iter().flatten().filter(is_near);
        let mut left = HOLD.saturating_sub(there);
        beside
            .filter(may)
            .filter(|p| !self.alone.contains(&(*p as u32)))
            .map(|page| Draw::all(page as u32, place.size(page)))
            .filter(|draw| draw.is_fair() && dots(draw.size) <= FEW)
            .take_while(|draw| {
                left = left.saturating_sub(bytes(draw));
                left > 0
            })
            .filter(is_new)
            .collect()
    }

    /// Lets go of what is far from what is seen until there is room for that, and then of what is seen but not needed.
    pub fn make_room(&mut self, place: &Place, all: &[Draw]) {
        let is_new = |d: &&Draw| !self.is_there(d);
        let more: u64 = all.iter().filter(is_new).map(bytes).sum();
        let (most, least) = if self.is_alone(all) {
            (0, FAR)
        } else {
            (HOLD.saturating_sub(more), 1)
        };
        let (seen, tight) = (place.seen(), tight(place));
        while self.bytes() > most {
            let use_of = |n: &usize| {
                let draw = &self.pieces[*n].draw;
                (rank(draw, place, &seen, tight, all), waste(draw, place))
            };
            let last = (0..self.pieces.len()).max_by_key(use_of);
            match last.filter(|n| use_of(n).0 >= least) {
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
        let new = piece.draw;
        self.were.insert(new.page);
        self.alone.remove(&new.page);
        let page = new.page as usize;
        if page >= place.count() {
            return;
        }
        let size = size_of(place, page);
        let is_now = new.size == size;
        // What comes late for another size than it has by now is of no use beside what is clear.
        if !is_now && !piece.is_whole() && self.is_clear(page, place) {
            return;
        }
        self.pieces.retain(|p| p.draw != new);
        let is_behind = |p: &Piece| p.is_whole() && p.draw.size != size;
        let is_strip = |d: &Draw| strips(d.page, size).any(|s| s == *d);
        if piece.is_whole() && !is_now {
            let is_old = |p: &Piece| p.draw.page == new.page && is_behind(p);
            self.pieces.retain(|p| !is_old(p));
        }
        self.pieces.push(piece);
        // What was there before is seen through the gaps until there are none.
        if is_now && self.is_clear(page, place) {
            let is_all = new.area == size
                || is_strip(&new) && strips(new.page, size).all(|s| self.is_there(&s));
            let stays = |p: &Piece| {
                p.draw == new || is_behind(p) && !is_all || is_strip(&p.draw) && is_strip(&new)
            };
            let is_kept = |p: &Piece| p.draw.page != new.page || stays(p);
            let (kept, old) = std::mem::take(&mut self.pieces)
                .into_iter()
                .partition(is_kept);
            self.pieces = kept;
            // It may be what was there before that makes it clear, and not the new one.
            if !self.is_clear(page, place) {
                self.pieces.extend::<Vec<_>>(old);
            }
        }
        self.make_room(place, &[]);
    }

    /// It will not come. Whether anything looks different for that.
    pub fn fail(&mut self, draw: &Draw, not: Not, place: &Place) -> bool {
        let page = draw.page as usize;
        if let Not::Failed(failed) = not {
            if page < place.count() && self.is_clear(page, place) {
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

/// From this on nothing of it is seen.
const FAR: usize = 3;

/// How soon it is let go of: what is needed never is.
fn rank(
    draw: &Draw,
    place: &Place,
    seen: &Range<usize>,
    tight: Option<f64>,
    all: &[Draw],
) -> usize {
    let page = draw.page as usize;
    if !seen.contains(&page) {
        // In the order in which those beside it are made, and after those that would have to be made anew.
        let far = if page < seen.start {
            2 * (seen.start - page)
        } else {
            2 * (page - seen.end) + 1
        };
        let is_old = page >= place.count() || draw.size != place.size(page);
        return FAR + far + if is_old { usize::MAX / 2 } else { 0 };
    }
    let Some((size, part)) = aim(place, page).filter(|_| page < place.count()) else {
        return FAR;
    };
    if !is_in(draw, size, &part) {
        return FAR;
    }
    let is_strip = tight.is_none() && strips(draw.page, size).any(|s| s == *draw);
    let most = match tight {
        Some(more) => around(draw.page, size, &part, more),
        None => first_of(draw.page, size, &part),
    };
    // There may be a little more of one that was made further on.
    let most = dots(most.area) + dots(most.area) / 8;
    if draw.size != size || !is_strip && dots(draw.area) > most {
        return 2;
    }
    let is_replaced = !is_strip && all.iter().any(|d| d.page == draw.page && d != draw);
    usize::from(is_replaced)
}

/// How many dots of it are not seen, or not as they are to be.
fn waste(draw: &Draw, place: &Place) -> u64 {
    let of = dots(draw.area);
    let page = draw.page as usize;
    let aim = (page < place.count()).then(|| aim(place, page)).flatten();
    let Some((_, part)) = aim.filter(|(size, _)| *size == draw.size) else {
        return of;
    };
    let side = |at: u32, length: u32, from: u32, long: u32| {
        (at + length).min(from + long).saturating_sub(at.max(from))
    };
    let seen = (
        side(draw.at.0, draw.area.0, part.at.0, part.area.0),
        side(draw.at.1, draw.area.1, part.at.1, part.area.1),
    );
    of - dots(seen)
}

/// How large a page is to be made, and what is seen of it then. That is as large as it is seen, unless there are more dots
/// of it than may be made. None if nothing of it is seen.
fn aim(place: &Place, page: usize) -> Option<((u32, u32), Part)> {
    let (size, part) = (place.size(page), place.part(page)?);
    let by = (DENSE as f64 / dots(place.room()) as f64)
        .sqrt()
        .min(f64::from(WIDE) / f64::from(part.area.0));
    if by >= 1.0 {
        return Some((size, part));
    }
    // A little less, for a part of a dot is one.
    let by = by * 0.99;
    let side = |at: u32, length: u32, all: u32| {
        let now = ((f64::from(all) * by) as u32).max(1);
        let by = f64::from(now) / f64::from(all);
        let from = ((f64::from(at) * by) as u32).min(now - 1);
        let to = ((f64::from(at + length) * by).ceil() as u32).clamp(from + 1, now);
        (now, from, to - from)
    };
    let (w, x, wide) = side(part.at.0, part.area.0, size.0);
    let (h, y, high) = side(part.at.1, part.area.1, size.1);
    let part = Part {
        at: (x, y),
        area: (wide, high),
    };
    Some(((w, h), part))
}

fn size_of(place: &Place, page: usize) -> (u32, u32) {
    aim(place, page).map_or_else(|| place.size(page), |(size, _)| size)
}

/// If all that would be made for what is seen is too much: how much larger than what is seen of a page the part of it may be
/// that is made instead.
fn tight(place: &Place) -> Option<f64> {
    let (mut all, mut seen) = (0, 0);
    for page in place.seen() {
        let Some((size, part)) = aim(place, page) else {
            continue;
        };
        seen += dots(part.area);
        let mut strips = strips(page as u32, size)
            .filter(|s| is_in(s, size, &part))
            .peekable();
        all += match strips.peek() {
            Some(_) => strips.map(|s| bytes(&s)).sum(),
            None => bytes(&first_of(page as u32, size, &part)),
        };
    }
    (all > SEEN).then(|| (TIGHT as f64 / seen as f64).sqrt().clamp(1.0, 2.0))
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

/// All of a page, or as much around what is seen as is made soon.
fn first_of(page: u32, size: (u32, u32), part: &Part) -> Draw {
    let all = Draw::all(page, size);
    if dots(size) <= FEW && size.0 <= WIDE {
        return all;
    }
    // Half as much on each side, or less.
    let more = (PART as f64 / dots(part.area) as f64)
        .sqrt()
        .clamp(1.0, 2.0);
    around(page, size, part, more)
}

/// What is seen of a page, and what is around that, so that it is `more` times as wide and high.
fn around(page: u32, size: (u32, u32), part: &Part, more: f64) -> Draw {
    let side = |at: u32, length: u32, all: u32, most: u32| {
        let beside = (f64::from(length) * (more - 1.0) / 2.0) as u32;
        let beside = beside.min(most.saturating_sub(length) / 2);
        let from = at.saturating_sub(beside);
        let to = (at + length).saturating_add(beside).min(all);
        (from, to - from)
    };
    let (x, w) = side(part.at.0, part.area.0, size.0, WIDE);
    let (y, h) = side(part.at.1, part.area.1, size.1, u32::MAX);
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

    impl Held {
        fn wants(
            &self,
            place: &Place,
            is_there: impl Fn(usize) -> bool,
            asked: &[Draw],
        ) -> Vec<Draw> {
            let needs = self.needs(place, &is_there, asked);
            if needs.is_empty() {
                self.likes(place, is_there)
            } else {
                needs
            }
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
        assert!(!held.is_clear(1, &place));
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
    }

    /// A window that is larger than any, and pages that are wider.
    #[test]
    fn all_that_is_seen_is_made_however_much_that_is() {
        let mut wall = place(1, (9_000, 6_000));
        wall.set(8.0, None);
        all_seen(&wall);
        // One that is seen in all its width, and one beside it.
        let mut wide = Place::default();
        wide.add([(13_500.0, 150.0); 3]);
        wide.set_room((18_000, 180), 1.0);
        wide.set(1.0, None);
        assert_eq!(wide.size(0), (18_000, 200));
        all_seen(&wide);
        wide.set_room((1_000, 180), 1.0);
        all_seen(&wide);
        // Six at a time, of which each might be made at once, but not all.
        let mut six = Place::default();
        six.add([(11_250.0, 262.5); 9]);
        six.set_room((3_840, 2_160), 1.0);
        six.set(1.0, None);
        six.go(0);
        assert_eq!((six.size(0), six.seen()), ((15_000, 350), 0..6));
        let made = all_seen(&six);
        assert!(made.iter().take(6).all(|d| d.area.0 < 15_000));
    }

    /// Until all that is seen is there, with nothing there before.
    fn all_seen(place: &Place) -> Vec<Draw> {
        let mut held = Held::default();
        let made = all(&mut held, place);
        for page in place.seen() {
            assert!(held.is_clear(page, place), "{page} of {place:?}");
            assert_eq!(held.gaps(page, place), []);
        }
        made
    }

    #[test]
    fn whatever_one_does_it_is_clear_in_the_end_and_never_too_much() {
        let mut number = 7_u64;
        let mut next = |below: u64| {
            number = number
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695);
            (number >> 33) % below
        };
        for _ in 0..60 {
            let mut place = Place::default();
            let mut held = Held::default();
            let side = |n: u64| [60.0, 300.0, 600.0, 842.0, 3_000.0, 14_400.0][n as usize];
            place.add(
                (0..12)
                    .map(|_| (side(next(6)), side(next(6))))
                    .collect::<Vec<_>>(),
            );
            let mut late: Vec<Draw> = Vec::new();
            for _ in 0..25 {
                match next(6) {
                    0 => {
                        let room = [(700, 500), (1_900, 1_000), (3_840, 2_100), (7_680, 4_320)];
                        place.set_room(room[next(4) as usize], [1.0, 1.5, 2.0][next(3) as usize]);
                    }
                    1 => _ = place.set([0.25, 1.0, 2.5, 8.0][next(4) as usize], None),
                    2 => _ = place.go(next(12) as usize),
                    3 => _ = place.fit([How::Width, How::Whole][next(2) as usize]),
                    _ => _ = place.by(next(900) as f64 - 450.0, next(3_000) as f64 - 1_500.0),
                }
                // What was asked for before comes late, and nothing that is clear is less so for that.
                if let Some(draw) = late.pop() {
                    let is_clear = |held: &Held| {
                        let clear = place.seen().filter(|p| held.is_clear(*p, &place));
                        clear.collect::<Vec<_>>()
                    };
                    let was = is_clear(&held);
                    held.add(piece(draw), &place);
                    let now = is_clear(&held);
                    assert!(was.iter().all(|p| now.contains(p)), "{draw:?} of {place:?}");
                }
                // Now and then somebody goes on before all of it is there.
                if next(3) == 0 {
                    let wants = held.wants(&place, |_| true, &[]);
                    late.clone_from(&wants);
                    held.make_room(&place, &wants);
                    if let Some(draw) = wants.first() {
                        held.add(piece(*draw), &place);
                    }
                    continue;
                }
                all(&mut held, &place);
                for page in place.seen() {
                    assert!(held.is_clear(page, &place), "{page} of {place:?}");
                }
            }
        }
    }

    #[test]
    fn what_is_clear_stays_so_when_a_part_comes_that_is_not_seen() {
        let mut place = Place::default();
        place.add(vec![(4_000.0, 2_000.0)]);
        // So large a window that only what is seen is made.
        place.set_room((7_680, 1_000), 1.0);
        place.set(1.0, None);
        place.by(0.0, 1e6);
        let mut held = Held::default();
        let size = size_of(&place, 0);
        let part = place.part(0).unwrap();
        let seen = around(0, size, &part, 1.5);
        held.add(piece(seen), &place);
        place.set_room((3_000, 600), 1.0);
        place.by(0.0, 1e6);
        assert!(tight(&place).is_none() && held.is_clear(0, &place));
        let part = place.part(0).unwrap();
        let (now, later): (Vec<_>, Vec<_>) = strips(0, size).partition(|s| is_in(s, size, &part));
        assert!(!now.is_empty() && !later.is_empty());
        for strip in later.into_iter().chain(now) {
            held.add(piece(strip), &place);
            assert!(held.is_clear(0, &place), "{strip:?}");
        }
        // By now it is not needed any more.
        assert!(!held.is_there(&seen));
    }

    #[test]
    fn what_is_not_there_of_a_page_is_known() {
        let mut place = place(1, (1_000, 1_000));
        place.set(8.0, None);
        place.go(0);
        let mut held = Held::default();
        let part = place.part(0).unwrap();
        assert_eq!(held.gaps(0, &place), [part]);
        held.add(piece(held.wants(&place, |_| true, &[])[0]), &place);
        assert_eq!(held.gaps(0, &place), []);
        let end = held.pieces[0].draw.area.1;
        place.by(0.0, f64::from(end) - 300.0);
        let part = place.part(0).unwrap();
        let gap = Part {
            at: (part.at.0, end),
            area: (1_000, 700),
        };
        assert_eq!(held.gaps(0, &place), [gap]);
        // It is seen anyhow if all of it is there, however small.
        held.add(piece(Draw::all(0, (60, 80))), &place);
        assert_eq!(held.gaps(0, &place), []);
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

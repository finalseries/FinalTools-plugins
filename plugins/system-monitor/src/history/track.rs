//! The recorded minutes one after the other, with what is missing between them: what the person looks along (SM-REQ-1018).
//! Where a minute is goes by which one it was, and never by the clock.

use super::segment::LONG;
use super::view::{Hour, Index, Point, Strips};
use super::{Gap, Time};

/// So many minutes of a gap are drawn as long as they were.
const SHORT: u64 = 3600;
/// By so much, in milliseconds, the clock and what passed are apart when it was set. The limit is two minutes, and Windows
/// moves the clock a little all the time (SM-EDGE-1001).
const SET: i64 = 119_000;
/// The least that is drawn of a gap, so that it is seen however short it was.
const LEAST: f32 = 3.;

/// What the person can choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// By its place.
    Minute(u64),
    /// What is missing before the minute of that place.
    Before(u64),
    /// A file that cannot be read, by the place of its first minute.
    Lost(u64),
}

impl Spot {
    pub fn place(self) -> u64 {
        match self {
            Spot::Minute(place) | Spot::Before(place) | Spot::Lost(place) => place,
        }
    }

    /// In the order in which they were.
    fn order(self) -> (u64, bool) {
        (self.place(), !matches!(self, Spot::Before(_)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// One minute after the other.
    Minutes {
        /// Windows was started before the first of them, and the clock was set.
        restarted: bool,
        set: bool,
    },
    /// So many seconds, or None when that cannot be told.
    Gap(Option<u64>, Gap),
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    /// The place of its first minute, or of the one after the gap, and how many there are.
    pub first: u64,
    pub count: u64,
    pub what: What,
}

impl Piece {
    fn is_fixed(&self) -> bool {
        matches!(self.what, What::Gap(long, _) if long.is_none_or(|l| l > SHORT))
    }

    /// In minutes.
    fn long(&self) -> f64 {
        match self.what {
            What::Gap(long, _) => long.unwrap_or(0) as f64 / 60.,
            _ => self.count as f64,
        }
    }

    pub fn spot(&self) -> Spot {
        match self.what {
            What::Minutes { .. } => Spot::Minute(self.first),
            What::Gap(..) => Spot::Before(self.first),
            What::Lost => Spot::Lost(self.first),
        }
    }

    fn has(&self, spot: Spot) -> bool {
        let is_kind = matches!(
            (self.what, spot),
            (What::Minutes { .. }, Spot::Minute(_))
                | (What::Gap(..), Spot::Before(_))
                | (What::Lost, Spot::Lost(_))
        );
        is_kind && (self.first..self.first + self.count.max(1)).contains(&spot.place())
    }
}

/// What is between a minute and the next that was recorded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Between {
    gap: Option<(Option<u64>, Gap)>,
    restarted: bool,
    set: bool,
}

fn between(before: &Time, after: &Time) -> Between {
    let clock = after.at - before.at;
    let passed = (i64::from(after.minute) - i64::from(before.minute)) * 60_000;
    let is_same = before.run == after.run;
    let set = is_same && (clock - passed).abs() >= SET;
    // By the clock to the second; when that was set, by the minutes that passed.
    let long = if set { passed } else { clock } - i64::from(before.seconds) * 1000;
    let long = match is_same {
        true => Some(long.max(0)),
        false => (long >= 0).then_some(long),
    };
    let long = long.map(|l| (l as u64).div_ceil(1000));
    Between {
        gap: after.before.map(|why| (long, why)),
        restarted: before.boot != after.boot,
        set,
    }
}

/// Some of the minutes, and all that is between them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub first: u64,
    pub end: u64,
    pub pieces: Vec<Piece>,
}

/// From where to where each piece is, in pixels.
pub type Laid = Vec<(f32, f32)>;

impl Track {
    /// Those from `first` to before `end`.
    pub fn new(index: &Index, first: u64, end: u64) -> Track {
        let mut pieces: Vec<Piece> = Vec::new();
        let mut before: Option<Time> = None;
        let of = |h: &&Hour| h.end() > first && h.first < end;
        // Before which place all is known, or known to be lost.
        let mut next = first.max(index.range().0);
        let lost = |from: u64, to: u64| {
            let (from, to) = (from.max(first), to.min(end));
            (from < to).then_some(Piece {
                first: from,
                count: to.saturating_sub(from),
                what: What::Lost,
            })
        };
        for hour in index.hours.iter().filter(of) {
            // A file is not there at all.
            if let Some(piece) = lost(next, hour.first) {
                pieces.push(piece);
                before = None;
            }
            let from = next.max(hour.first);
            next = next.max(hour.end());
            let Ok(head) = &hour.head else {
                pieces.extend(lost(from, hour.end()));
                before = None;
                continue;
            };
            for (n, time) in head.times.iter().enumerate() {
                let place = hour.first + n as u64;
                if place < from || place >= end {
                    continue;
                }
                let mut is = before.map(|b| between(&b, time)).unwrap_or_default();
                if before.is_none() && !pieces.is_empty() {
                    // It is not known what was before it, and so not how long this was either.
                    is.gap = time.before.map(|why| (None, why));
                }
                if let Some((long, why)) = is.gap {
                    pieces.push(Piece {
                        first: place,
                        count: 0,
                        what: What::Gap(long, why),
                    });
                }
                match pieces.last_mut() {
                    Some(piece) if before.is_some() && is == Between::default() => piece.count += 1,
                    _ => pieces.push(Piece {
                        first: place,
                        count: 1,
                        what: What::Minutes {
                            restarted: is.restarted,
                            set: is.set,
                        },
                    }),
                }
                before = Some(*time);
            }
        }
        // The one that is not there may be the last that is shown.
        pieces.extend(lost(next, index.range().1));
        Track { first, end, pieces }
    }

    /// In so many pixels. A long gap has `fixed` of them, or less when there are too many (SM-REQ-1018).
    pub fn lay(&self, wide: f32, fixed: f32) -> Laid {
        let count = self.pieces.iter().filter(|p| p.is_fixed()).count();
        let all: f64 = self
            .pieces
            .iter()
            .filter(|p| !p.is_fixed())
            .map(Piece::long)
            .sum();
        let fixed = match (count, all > 0.) {
            (0, _) => 0.,
            (_, true) => fixed.min(wide * 0.3 / count as f32),
            (_, false) => wide / count as f32,
        };
        let each = f64::from(wide - fixed * count as f32) / all.max(1e-9);
        let mut at = 0.;
        let lay = |piece: &Piece| {
            let long = match piece.is_fixed() {
                true => f64::from(fixed),
                false => piece.long() * each,
            };
            let from = at;
            at += long;
            (from as f32, at as f32)
        };
        self.pieces.iter().map(lay).collect()
    }

    fn piece(&self, spot: Spot) -> Option<usize> {
        self.pieces.iter().position(|p| p.has(spot))
    }

    /// From where to where a spot is.
    pub fn place(&self, laid: &Laid, spot: Spot) -> Option<(f32, f32)> {
        let n = self.piece(spot)?;
        let (piece, (from, to)) = (&self.pieces[n], laid[n]);
        let Spot::Minute(place) = spot else {
            return Some((from, to));
        };
        let each = (to - from) / piece.count as f32;
        let from = from + each * (place - piece.first) as f32;
        Some((from, from + each))
    }

    fn is_minutes(&self, n: usize) -> bool {
        matches!(self.pieces[n].what, What::Minutes { .. })
    }

    /// The minutes that are drawn in the pixel of `x`, each by its middle. Between two of them the clock may have been set, or
    /// Windows started, but none is missing.
    fn drawn(&self, laid: &Laid, n: usize, x: f32) -> std::ops::Range<u64> {
        let (left, right) = (x.floor(), x.floor() + 1.);
        let before = |n: usize, x: f32| {
            let (piece, (from, to)) = (&self.pieces[n], laid[n]);
            let each = (to - from) / piece.count as f32;
            let count = ((x - from) / each - 0.5).ceil().max(0.) as u64;
            piece.first + count.min(piece.count)
        };
        let (mut low, mut high) = (n, n);
        while low > 0 && laid[low].0 > left && self.is_minutes(low - 1) {
            low -= 1;
        }
        while high + 1 < laid.len() && laid[high].1 < right && self.is_minutes(high + 1) {
            high += 1;
        }
        before(low, left)..before(high, right)
    }

    /// The minute without a value whose gap is drawn at `x`, which may be wider than the minute is.
    fn missing(&self, laid: &Laid, x: f32, has_value: impl Fn(u64) -> bool) -> Option<u64> {
        let wide = laid.last()?.1;
        let mut nearest: Option<(f32, u64)> = None;
        for (piece, (from, to)) in self.pieces.iter().zip(laid) {
            let is_near = *from <= x + LEAST && *to >= x - LEAST;
            if !is_near || !matches!(piece.what, What::Minutes { .. }) {
                continue;
            }
            let each = (to - from) / piece.count as f32;
            let count = |x: f32| ((x - from) / each).max(0.) as u64;
            for n in count(x - LEAST)..count(x + LEAST).saturating_add(1).min(piece.count) {
                let left = from + each * n as f32;
                let (first, end) = seen((left, left + each), wide);
                let away = (left + each / 2. - x).abs();
                let is_nearer = nearest.is_none_or(|(known, _)| away < known);
                if is_nearer && (first..end).contains(&x) && !has_value(piece.first + n) {
                    nearest = Some((away, piece.first + n));
                }
            }
        }
        nearest.map(|(_, place)| place)
    }

    /// What is at `x`. Of several minutes in one pixel it is the one with the highest value, which is the one that is seen:
    /// `most` has none for one of which there is nothing.
    pub fn at(&self, laid: &Laid, x: f32, most: impl Fn(u64) -> Option<f32>) -> Option<Spot> {
        let wide = laid.last()?.1;
        let is_drawn = |n: &usize| {
            let (from, to) = match self.is_minutes(*n) {
                true => laid[*n],
                false => seen(laid[*n], wide),
            };
            (from..to).contains(&x)
        };
        // What is missing is drawn over what is beside it.
        let mut all = (0..laid.len()).filter(is_drawn);
        let gap = all.clone().find(|n| !self.is_minutes(*n));
        if gap.is_none() {
            if let Some(place) = self.missing(laid, x, |place| most(place).is_some()) {
                return Some(Spot::Minute(place));
            }
        }
        let n = gap.or(all.next()).unwrap_or(laid.len() - 1);
        let (piece, (from, to)) = (&self.pieces[n], laid[n]);
        if !matches!(piece.what, What::Minutes { .. }) {
            return Some(piece.spot());
        }
        let each = (to - from) / piece.count as f32;
        let mut best = piece.first + (((x - from) / each).max(0.) as u64).min(piece.count - 1);
        let within = self.drawn(laid, n, x);
        // Where each has a pixel or more of its own, it is the one at `x`.
        if each < 1. && !within.is_empty() {
            best = best.clamp(within.start, within.end - 1);
            for place in within {
                if most(place) > most(best) {
                    best = place;
                }
            }
        }
        Some(Spot::Minute(best))
    }

    /// The next one to the left or right. None at the end.
    pub fn next(&self, from: Spot, is_right: bool) -> Option<Spot> {
        let n = self.piece(from)?;
        let piece = &self.pieces[n];
        let within = match (from, is_right) {
            (Spot::Minute(at), true) => Some(at + 1).filter(|at| *at < piece.first + piece.count),
            (Spot::Minute(at), false) => at.checked_sub(1).filter(|at| *at >= piece.first),
            _ => None,
        };
        if let Some(at) = within {
            return Some(Spot::Minute(at));
        }
        match is_right {
            true => self.pieces.get(n + 1).map(Piece::spot),
            false => n.checked_sub(1).map(|n| self.pieces[n].last()),
        }
    }

    pub fn first_spot(&self) -> Option<Spot> {
        self.pieces.first().map(Piece::spot)
    }

    pub fn last_spot(&self) -> Option<Spot> {
        self.pieces.last().map(Piece::last)
    }

    pub fn has(&self, spot: Spot) -> bool {
        self.piece(spot).is_some()
    }

    /// Which piece a spot is in, for the list of them.
    pub fn row(&self, spot: Spot) -> Option<usize> {
        self.piece(spot)
    }

    /// `of` for each of the minutes, with what there is of a line in it.
    pub fn each(
        &self,
        index: &Index,
        strips: &Strips,
        line: usize,
        mut of: impl FnMut(usize, u64, &Time, Point),
    ) {
        let mut hour = 0;
        for (n, piece) in self.pieces.iter().enumerate() {
            if !matches!(piece.what, What::Minutes { .. }) {
                continue;
            }
            let (mut at, end) = (piece.first, piece.first + piece.count);
            while at < end {
                while index.hours.get(hour).is_some_and(|h| h.end() <= at) {
                    hour += 1;
                }
                let Some(own) = index.hours.get(hour) else {
                    return;
                };
                let Ok(head) = &own.head else { return };
                let to = end.min(own.end());
                let times = &head.times[(at - own.first) as usize..(to - own.first) as usize];
                for (time, point) in times.iter().zip(strips.points(hour, at, line)) {
                    of(n, at, time, point);
                    at += 1;
                }
            }
        }
    }
}

impl Piece {
    fn last(&self) -> Spot {
        match self.what {
            What::Minutes { .. } => Spot::Minute(self.first + self.count - 1),
            _ => self.spot(),
        }
    }
}

/// What there is to be said of a line in words (SM-REQ-1021).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Summary {
    /// The least average, and the most with the place of its minute. None when there is no value.
    pub range: Option<(f32, f32, u64)>,
    /// In seconds.
    pub gaps: u64,
    /// Gaps of which it cannot be told how long they were.
    pub unsure: u32,
}

pub fn summary(track: &Track, index: &Index, strips: &Strips, line: usize) -> Summary {
    let mut all = Summary::default();
    for piece in &track.pieces {
        match piece.what {
            What::Gap(Some(long), _) => all.gaps += long,
            // How much was in what cannot be read is only guessed from its neighbours.
            What::Gap(None, _) | What::Lost => all.unsure += 1,
            What::Minutes { .. } => {}
        }
    }
    track.each(index, strips, line, |_, place, time, point| match point {
        Point::Value { average, most, .. } => {
            all.range = Some(match all.range {
                None => (average, most, place),
                Some((low, high, _)) if most > high => (low.min(average), most, place),
                Some((low, high, at)) => (low.min(average), high, at),
            });
        }
        Point::Gap(_) | Point::Lost => all.gaps += u64::from(time.seconds),
    });
    all
}

/// From left to right in pixels, and from 0 to 1 upwards.
pub type At = (f32, f32);

/// What is drawn of a line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plot {
    pub average: Vec<Vec<At>>,
    pub most: Vec<Vec<At>>,
    pub gaps: Vec<(f32, f32)>,
}

/// From where to where it is drawn what is missing, however short it was.
fn seen((from, to): (f32, f32), wide: f32) -> (f32, f32) {
    let more = (LEAST - (to - from)).max(0.) / 2.;
    let from = (from - more).clamp(0., (wide - LEAST).max(0.));
    (from, (to + more).max(from + LEAST).min(wide))
}

/// `top` is the value at the top. Of several minutes in one place the highest is left, and every gap is seen (SM-REQ-1019).
pub fn plot(
    (track, laid): (&Track, &Laid),
    index: &Index,
    strips: &Strips,
    line: usize,
    top: f64,
) -> Plot {
    let mut plot = Plot::default();
    let wide = laid.last().map_or(0., |l| l.1);
    let mut gaps: Vec<(f32, f32)> = Vec::new();
    let mut gap = |from: f32, to: f32| {
        let (from, to) = seen((from, to), wide);
        match gaps.last_mut() {
            Some(last) if last.1 >= from => last.1 = last.1.max(to),
            _ => gaps.push((from, to)),
        }
    };
    let put = |runs: &mut Vec<Vec<At>>, is_new: bool, at: At| {
        if is_new {
            runs.push(Vec::new());
        }
        let Some(run) = runs.last_mut() else { return };
        match run.last_mut() {
            Some(last) if last.0.floor() == at.0.floor() => {
                if at.1 > last.1 {
                    *last = at;
                }
            }
            _ => run.push(at),
        }
    };
    let (mut is_on, mut on) = (false, None);
    let mut done = 0;
    let is_minutes = |n: usize| track.is_minutes(n);
    track.each(index, strips, line, |n, place, _, point| {
        if on != Some(n) {
            // Those before it that are not of minutes.
            for (from, to) in (done..n).filter(|n| !is_minutes(*n)).map(|n| laid[n]) {
                gap(from, to);
                is_on = false;
            }
            (on, done) = (Some(n), n);
        }
        let ((from, to), piece) = (laid[n], &track.pieces[n]);
        let each = (to - from) / piece.count as f32;
        let from = from + each * (place - piece.first) as f32;
        let Point::Value { average, most, .. } = point else {
            gap(from, from + each);
            is_on = false;
            return;
        };
        let x = from + each / 2.;
        let is_new = !std::mem::replace(&mut is_on, true);
        put(
            &mut plot.average,
            is_new,
            (x, (f64::from(average) / top) as f32),
        );
        put(&mut plot.most, is_new, (x, (f64::from(most) / top) as f32));
    });
    for (from, to) in (done..laid.len())
        .filter(|n| !is_minutes(*n))
        .map(|n| laid[n])
    {
        gap(from, to);
    }
    plot.gaps = gaps;
    plot
}

/// How far a step to the left or right goes, and how many minutes are shown at once.
pub const SPANS: [Option<u64>; 4] = [
    Some(LONG as u64),
    Some(24 * LONG as u64),
    Some(168 * LONG as u64),
    None,
];

/// What is shown of `range` when so many minutes are to be, the last of them before `end`. None is the newest.
pub fn shown(range: (u64, u64), span: Option<u64>, end: Option<u64>) -> (u64, u64) {
    let (first, last) = range;
    let Some(span) = span else { return range };
    let least = (first + span).min(last);
    let end = end.map_or(last, |end| end.clamp(least, last));
    (end.saturating_sub(span).max(first), end)
}

/// Which of two comes first.
pub fn is_before(a: Spot, b: Spot) -> bool {
    a.order() < b.order()
}

#[cfg(test)]
mod tests;

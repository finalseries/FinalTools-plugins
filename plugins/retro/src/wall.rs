//! Where the covers are on the wall. It has rows of covers, and with enough games it never ends: every row has all of them, each
//! row beginning at another one. With few of them a game would be next to itself, so then each is there once and the wall
//! has an end.
//!
//! The wall is measured in units of its own. What is in the middle of the panel is large and pushes the others aside.

/// The middle of what is looked at in a panel of `size`: above its own, for there are words under it.
pub fn middle(size: (f32, f32)) -> (f32, f32) {
    (size.0 / 2., size.1 * 0.405)
}

/// How high a cover is, and the one in the middle.
pub const LOW: f32 = 152.;
pub const HIGH: f32 = 290.;
const GAP: f32 = 14.;
const ROW: f32 = LOW + GAP;
/// With fewer games than this the wall has an end.
pub const ENDLESS: usize = 15;
/// How far it can be zoomed.
pub const FAR: f32 = 0.4;
pub const NEAR: f32 = 1.35;

/// A cover on the wall: its row, and which it is there from the row's own first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct At {
    pub row: i32,
    pub column: i32,
}

/// The same with where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub at: At,
    /// Which game.
    pub game: usize,
    /// How often this row had all games before it: another picture of the same game each time.
    pub round: i32,
    pub x: f32,
    pub y: f32,
    pub wide: f32,
}

/// A cover as it is in the panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub spot: Spot,
    /// Its middle.
    pub x: f32,
    pub y: f32,
    pub wide: f32,
    pub high: f32,
    /// How much it is the one in the middle, up to 1.
    pub near: f32,
}

impl Seen {
    pub fn has(&self, x: f32, y: f32) -> bool {
        (x - self.x).abs() < self.wide / 2. && (y - self.y).abs() < self.high / 2.
    }
}

/// Where one looks from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Wall {
    /// How wide each cover is, in the order of the games.
    wide: Vec<f32>,
    /// Where the middle of each is when they all stand in one row, twice over; and how long that row is once.
    middles: Vec<f32>,
    long: f32,
    /// By how many games a row begins later than the one above it.
    turn: usize,
    /// The rows of a wall that has an end.
    rows: Option<Vec<Vec<Spot>>>,
}

impl Wall {
    /// `ratios`: how wide each game's cover is for its height, in the order the games are wanted.
    pub fn new(ratios: &[f32]) -> Wall {
        let wide: Vec<f32> = ratios.iter().map(|r| r * LOW).collect();
        let mut middles = Vec::with_capacity(wide.len() * 2);
        let mut x = 0.;
        for w in wide.iter().chain(&wide) {
            middles.push(x + w / 2.);
            x += w + GAP;
        }
        let count = wide.len();
        let mut wall = Wall {
            long: x / 2.,
            turn: turn(count),
            wide,
            middles,
            rows: None,
        };
        if count < ENDLESS {
            wall.rows = Some(wall.once());
        }
        wall
    }

    /// How far this one can be zoomed out: one that has an end is all there sooner.
    pub fn far(&self) -> f32 {
        if self.rows.is_some() {
            0.6
        } else {
            FAR
        }
    }

    pub fn is_empty(&self) -> bool {
        self.wide.is_empty()
    }

    /// Each game once: the first in the middle, the next beside it, and then around them, row by row outwards.
    fn once(&self) -> Vec<Vec<Spot>> {
        let count = self.wide.len();
        let rows = match count {
            0..4 => 1,
            4..10 => 3,
            _ => 5,
        };
        let middle = rows / 2;
        // Which row the next one goes in: the one with the most room, that of the middle for the same.
        let mut inside = vec![Vec::new(); rows];
        let mut long = vec![0_f32; rows];
        for (game, wide) in self.wide.iter().enumerate() {
            let away = |r: usize| (r as i32 - middle as i32).unsigned_abs() as f32;
            let score = |r: usize| long[r] + away(r) * LOW * 1.6;
            let row = (0..rows)
                .min_by(|a, b| score(*a).total_cmp(&score(*b)))
                .unwrap_or(middle);
            long[row] += wide + GAP;
            // By turns on the right and on the left.
            match inside[row].len() % 2 {
                1 => inside[row].push(game),
                _ => inside[row].insert(0, game),
            }
        }
        let place = |(r, games): (usize, Vec<usize>)| {
            let row = r as i32 - middle as i32;
            let mut x = match games.iter().position(|g| *g == 0) {
                // The first game is in the middle of the wall.
                Some(at) => {
                    let before: f32 = games[..at].iter().map(|g| self.wide[*g] + GAP).sum();
                    -before - self.wide[0] / 2.
                }
                None => {
                    let all: f32 = games.iter().map(|g| self.wide[*g] + GAP).sum();
                    (GAP - all) / 2.
                }
            };
            let mut spots = Vec::new();
            for (column, game) in games.into_iter().enumerate() {
                let wide = self.wide[game];
                let column = column as i32;
                spots.push(Spot {
                    at: At { row, column },
                    game,
                    round: 0,
                    x: x + wide / 2.,
                    y: row as f32 * ROW,
                    wide,
                });
                x += wide + GAP;
            }
            spots
        };
        inside.into_iter().enumerate().map(place).collect()
    }

    fn row(&self, row: i32) -> Option<&[Spot]> {
        let rows = self.rows.as_ref()?;
        let at = row + rows.len() as i32 / 2;
        let row = rows.get(usize::try_from(at).ok()?)?;
        (!row.is_empty()).then_some(row)
    }

    /// The first game of an endless row, and where its row begins.
    fn begins(&self, row: i32) -> (usize, f32) {
        let count = self.wide.len();
        let first = (i64::from(row) * self.turn as i64).rem_euclid(count as i64) as usize;
        // Every other row is half a cover further, or two gaps would meet.
        let along = if row % 2 == 0 { 0. } else { LOW * 0.75 };
        (first, along - self.wide[first] / 2.)
    }

    /// The cover at a place that there is.
    pub fn spot(&self, at: At) -> Option<Spot> {
        if self.is_empty() {
            return None;
        }
        if self.rows.is_some() {
            let column = usize::try_from(at.column).ok()?;
            return self.row(at.row)?.get(column).copied();
        }
        let count = self.wide.len() as i32;
        let (first, begins) = self.begins(at.row);
        let (round, one) = (at.column.div_euclid(count), at.column.rem_euclid(count));
        let place = first + one as usize;
        let game = place % self.wide.len();
        let wide = self.wide[game];
        let from = self.middles[first] - self.wide[first] / 2.;
        Some(Spot {
            at,
            game,
            round,
            x: begins + self.middles[place] - from + round as f32 * self.long,
            y: at.row as f32 * ROW,
            wide,
        })
    }

    /// The cover of `row` that is nearest to `x`.
    pub fn around(&self, row: i32, x: f32) -> Option<Spot> {
        let nearest = |all: &mut dyn Iterator<Item = Spot>| {
            all.min_by(|a, b| (a.x - x).abs().total_cmp(&(b.x - x).abs()))
        };
        if self.is_empty() {
            return None;
        }
        if self.rows.is_some() {
            return nearest(&mut self.row(row)?.iter().copied());
        }
        let count = self.wide.len();
        let (first, begins) = self.begins(row);
        let along = x - begins;
        let round = (along / self.long).floor();
        let within = along - round * self.long + self.middles[first] - self.wide[first] / 2.;
        let next = self.middles.partition_point(|m| *m < within) as i32 - first as i32;
        let column = round as i32 * count as i32 + next;
        nearest(&mut (column - 1..=column).filter_map(|column| self.spot(At { row, column })))
    }

    /// The cover that is nearest to a place, for the wall to come to rest at.
    pub fn nearest(&self, x: f32, y: f32) -> Option<Spot> {
        let rows = match &self.rows {
            // One of them may end long before `x`, so all are asked.
            Some(rows) => {
                let most = rows.len() as i32 / 2;
                -most..=most
            }
            None => {
                let middle = (y / ROW).round() as i32;
                middle - 1..=middle + 1
            }
        };
        let away = |s: &Spot| (s.x - x).hypot((s.y - y) * 1.4);
        rows.filter_map(|row| self.around(row, x))
            .min_by(|a, b| away(a).total_cmp(&away(b)))
    }

    /// The one beside `from`, by how many to the right and down.
    pub fn beside(&self, from: Spot, right: i32, down: i32) -> Option<Spot> {
        if down != 0 {
            return self.around(from.at.row + down, from.x);
        }
        self.spot(At {
            column: from.at.column + right,
            ..from.at
        })
    }

    /// The copy of `game` that is nearest to a place.
    pub fn find(&self, game: usize, x: f32, y: f32) -> Option<Spot> {
        let away = |s: &Spot| (s.x - x).hypot(s.y - y);
        if let Some(rows) = &self.rows {
            let all = rows.iter().flatten();
            return all.copied().find(|s| s.game == game);
        }
        if game >= self.wide.len() {
            return None;
        }
        let (middle, count) = ((y / ROW).round() as i32, self.wide.len());
        // It is in every row. Outwards from the middle one, until a row is further away than what was found.
        let mut best: Option<Spot> = None;
        for far in 0..=count as i32 {
            let least = (far as f32 - 0.5) * ROW;
            if best.as_ref().is_some_and(|b| away(b) <= least) {
                break;
            }
            // The middle one is one row, not two.
            let rows = [middle + far, middle - far];
            for row in rows.into_iter().take(1 + far.min(1) as usize) {
                let (first, _) = self.begins(row);
                let one = ((game + count - first) % count) as i32;
                let Some(spot) = self.spot(At { row, column: one }) else {
                    continue;
                };
                let round = ((x - spot.x) / self.long).round() as i32;
                let column = one + round * count as i32;
                let spot = self.spot(At { row, column });
                best = best
                    .into_iter()
                    .chain(spot)
                    .min_by(|a, b| away(a).total_cmp(&away(b)));
            }
        }
        best
    }

    /// All that is seen in a panel of `size`, the one in the middle last.
    pub fn seen(&self, look: Look, size: (f32, f32)) -> Vec<Seen> {
        let mut all = Vec::new();
        let middle = middle(size);
        let small = look.zoom.min(1.);
        let top = ((look.y - 420. / small) / ROW).floor() as i32;
        let bottom = ((look.y + 430. / small) / ROW).ceil() as i32;
        for row in top..=bottom {
            let Some(nearest) = self.around(row, look.x) else {
                continue;
            };
            for (from, step) in [(0, -1), (1, 1)] {
                let mut column = nearest.at.column + from;
                while let Some(spot) = self.spot(At { row, column }) {
                    let seen = lens(spot, look, middle);
                    let (x, w) = (seen.x, seen.wide / 2.);
                    if x + w < -20. || x - w > size.0 + 20. {
                        break;
                    }
                    let (y, h) = (seen.y, seen.high / 2.);
                    if y + h > -10. && y - h < size.1 + 10. {
                        all.push(seen);
                    }
                    column += step;
                }
            }
        }
        all.sort_by(|a, b| a.near.total_cmp(&b.near));
        all
    }
}

/// About 0.382 of all, and such that all of them begin a row before one does again.
fn turn(count: usize) -> usize {
    let common = |mut a: usize, mut b: usize| {
        while b > 0 {
            (a, b) = (b, a % b);
        }
        a
    };
    let about = (count as f32 * 0.382).round() as usize;
    (about.max(1)..count)
        .find(|t| common(*t, count) == 1)
        .unwrap_or(1)
}

/// The middle grows and gently pushes its neighbours away; far off, all get smaller towards the edge.
fn lens(spot: Spot, look: Look, middle: (f32, f32)) -> Seen {
    let (dx, dy) = (spot.x - look.x, spot.y - look.y);
    let near = (-((dx / 175.).powi(2) + (dy / 112.).powi(2))).exp();
    let large = 1. + (HIGH / LOW - 1.) * near;
    let x = dx + 132. * (dx / 150.).tanh() * (-(dy / 105.).powi(2)).exp();
    let y = dy + 76. * (dy / 88.).tanh() / (1. + (dx / 900.).powi(2));
    let (x, y) = (x * look.zoom, y * look.zoom);
    let out = (1. - look.zoom).max(0.) / (1. - FAR);
    let edge = (((x / 600.).hypot(y / 350.) - 0.3) / 0.8).clamp(0., 1.);
    let edge = edge * edge * (3. - 2. * edge);
    let size = large * look.zoom * (1. - 0.55 * out * edge);
    Seen {
        spot,
        x: middle.0 + x,
        y: middle.1 + y,
        wide: spot.wide * size,
        high: LOW * size,
        near,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANEL: (f32, f32) = (980., 592.);
    const HOME: Look = Look {
        x: 0.,
        y: 0.,
        zoom: 1.,
    };

    fn wall(count: usize) -> Wall {
        // The two shapes that there are.
        let ratio = |n: usize| if n % 3 == 1 { 160. / 144. } else { 1.5 };
        Wall::new(&(0..count).map(ratio).collect::<Vec<_>>())
    }

    #[test]
    fn the_first_game_is_in_the_middle() {
        for count in 1..60 {
            let spot = wall(count).nearest(0., 0.).unwrap();
            assert_eq!(spot.game, 0, "{count}");
            assert!(spot.x.abs() < 0.01 && spot.y == 0., "{spot:?}");
        }
        assert_eq!(wall(0).nearest(0., 0.), None);
        assert_eq!(wall(0).seen(HOME, PANEL), []);
    }

    #[test]
    fn a_few_games_are_there_once() {
        for count in 1..ENDLESS {
            let wall = wall(count);
            let look = Look {
                zoom: wall.far(),
                ..HOME
            };
            let mut games: Vec<_> = wall.seen(look, PANEL).iter().map(|s| s.spot.game).collect();
            games.sort_unstable();
            assert_eq!(games, (0..count).collect::<Vec<_>>());
            for game in 0..count {
                let spot = wall.find(game, 0., 0.).unwrap();
                assert_eq!(wall.nearest(spot.x, spot.y).unwrap().game, game);
            }
            // However far the wall is thrown, it comes to rest at a game.
            assert!(wall.nearest(9000., -9000.).is_some());
        }
    }

    #[test]
    fn many_games_never_end() {
        for count in [ENDLESS, 16, 40, 333, 5000] {
            let wall = wall(count);
            for (x, y) in [(0., 0.), (90_000., -50_000.), (-90_000., 50_000.)] {
                let spot = wall.nearest(x, y).unwrap();
                assert!((spot.x - x).abs() < 160. && (spot.y - y).abs() < ROW);
                assert_eq!(wall.around(spot.at.row, spot.x).unwrap().at, spot.at);
                for zoom in [FAR, 1., NEAR] {
                    let seen = wall.seen(Look { x, y, zoom }, PANEL);
                    assert!(seen.len() > 6, "{count} {zoom} {}", seen.len());
                }
            }
        }
    }

    #[test]
    fn covers_of_a_row_stand_side_by_side() {
        for count in [3, 14, 15, 40] {
            let wall = wall(count);
            for row in -5..=5 {
                let Some(mut spot) = wall.around(row, 0.) else {
                    continue;
                };
                for _ in 0..count * 2 {
                    let Some(next) = wall.beside(spot, 1, 0) else {
                        break;
                    };
                    let between = next.x - spot.x - (next.wide + spot.wide) / 2.;
                    assert!((between - GAP).abs() < 0.05, "{count} {row} {between}");
                    assert_eq!(wall.beside(next, -1, 0).unwrap().at, spot.at);
                    spot = next;
                }
            }
        }
    }

    #[test]
    fn a_game_is_not_seen_next_to_itself() {
        for count in ENDLESS..80 {
            let wall = wall(count);
            for x in [0., 700., 5000.] {
                let look = Look { x, ..HOME };
                let seen = wall.seen(look, PANEL);
                for (n, a) in seen.iter().enumerate() {
                    for b in &seen[n + 1..] {
                        let near = (a.spot.x - b.spot.x).hypot(a.spot.y - b.spot.y) < 280.;
                        assert!(a.spot.game != b.spot.game || !near, "{count} {a:?} {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_nearest_copy_is_found() {
        for wall in [wall(40), wall(17), Wall::new(&[1.5; 40])] {
            for (x, y) in [(0., 0.), (1234., 567.), (-9000., 70.)] {
                let away = |s: &Spot| (s.x - x).hypot(s.y - y);
                // All that could be it, one after the other.
                let middle = (y / ROW).round() as i32;
                let mut nearest = vec![f32::MAX; wall.wide.len()];
                for row in middle - 20..=middle + 20 {
                    let from = wall.around(row, x).unwrap().at.column;
                    for column in from - 45..=from + 45 {
                        let spot = wall.spot(At { row, column }).unwrap();
                        nearest[spot.game] = nearest[spot.game].min(away(&spot));
                    }
                }
                for (game, nearest) in nearest.into_iter().enumerate() {
                    let spot = wall.find(game, x, y).unwrap();
                    assert_eq!(spot.game, game);
                    assert!((away(&spot) - nearest).abs() < 0.1, "{game} {spot:?}");
                }
            }
        }
        assert_eq!(wall(40).find(40, 0., 0.), None);
    }

    #[test]
    fn a_wall_with_an_end_comes_to_rest_at_the_nearest() {
        // Some rows end sooner than others.
        let gb = |n: &usize| [0, 1, 4, 7].contains(n);
        let nine = (0..9).map(|n| if gb(&n) { 160. / 144. } else { 1.5 });
        for wall in [Wall::new(&nine.collect::<Vec<_>>()), wall(5), wall(14)] {
            for (x, y) in [(-1500., 84.), (1500., -84.), (0., 900.), (-700., 0.)] {
                let away = |s: &Spot| (s.x - x).hypot((s.y - y) * 1.4);
                let all = wall.rows.iter().flatten().flatten();
                let nearest = all.map(away).fold(f32::MAX, f32::min);
                assert_eq!(away(&wall.nearest(x, y).unwrap()), nearest);
            }
        }
    }

    #[test]
    fn the_one_in_the_middle_is_large_and_last() {
        let wall = wall(30);
        let seen = wall.seen(HOME, PANEL);
        let last = seen.last().unwrap();
        let (x, y) = middle(PANEL);
        assert_eq!((last.x, last.y, last.high), (x, y, HIGH));
        assert!(last.has(x, y));
        for other in &seen[..seen.len() - 1] {
            assert!(!other.has(x, y));
        }
    }
}

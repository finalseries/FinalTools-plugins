//! How far the pointer went, in lengths of the screens as they say they are (AS-REQ-312). Where it was is forgotten with the
//! next place.

/// A screen: its edges in pixels, and how long one pixel is, in thousandths of a millimetre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub across: f64,
    pub down: f64,
}

const INCH: f64 = 25_400.;

impl Ground {
    /// `size` is what the screen says of itself, in millimetres, and `scale` how much larger Windows draws on it. Where a
    /// screen says nothing that can be it is taken to have 96 points to the inch (AS-REQ-313).
    pub fn new(edges: [i32; 4], size: (i32, i32), scale: f64) -> Ground {
        let [left, top, right, bottom] = edges;
        let usual = INCH / 96. / if scale > 0. { scale } else { 1. };
        let of = |pixels: i32, size: i32| f64::from(size) * 1000. / f64::from(pixels.max(1));
        let (across, down) = (of(right - left, size.0), of(bottom - top, size.1));
        // From 20 to 1,000 pixels to the inch, and about as high as they are wide.
        let can_be = |long: f64| (INCH / 1000. ..=INCH / 20.).contains(&long);
        let is_even = (0.5..=2.).contains(&(across / down.max(f64::MIN_POSITIVE)));
        let (across, down) = match can_be(across) && can_be(down) && is_even {
            true => (across, down),
            false => (usual, usual),
        };
        Ground {
            left,
            top,
            right,
            bottom,
            across,
            down,
        }
    }

    /// How much of the way from the one to the other is on this screen. Both are in the middle of their pixels, so none is on
    /// an edge, and nothing is on two screens.
    fn part(&self, from: (i32, i32), to: (i32, i32)) -> f64 {
        let middle = |at: i32| f64::from(at) + 0.5;
        let (mut begins, mut ends) = (0f64, 1f64);
        let axes = [
            (from.0, to.0, self.left, self.right),
            (from.1, to.1, self.top, self.bottom),
        ];
        for (from, to, low, high) in axes {
            let (from, way) = (middle(from), f64::from(to) - f64::from(from));
            let (low, high) = (f64::from(low), f64::from(high));
            if way == 0. {
                if !(low..high).contains(&from) {
                    return 0.;
                }
                continue;
            }
            let (one, other) = ((low - from) / way, (high - from) / way);
            begins = begins.max(one.min(other));
            ends = ends.min(one.max(other));
        }
        let (x, y) = (
            f64::from(to.0) - f64::from(from.0),
            f64::from(to.1) - f64::from(from.1),
        );
        (ends - begins).max(0.) * (x * self.across).hypot(y * self.down)
    }
}

/// It stands only on whole pixels, so that on its way aslant each step is one across or one down: added up these would be a third
/// too long. So it is measured from place to place, each so many pixels from the one before.
const STEP: i64 = 4;

#[derive(Debug, Default)]
pub struct Path {
    at: Option<(i32, i32)>,
    /// What there is of less than a thousandth of a millimetre.
    rest: f64,
}

impl Path {
    /// How far it went since, in thousandths of a millimetre.
    pub fn moves(&mut self, to: (i32, i32), screens: &[Ground]) -> u64 {
        let Some(from) = self.at else {
            self.at = Some(to);
            return 0;
        };
        let (x, y) = (
            i64::from(to.0) - i64::from(from.0),
            i64::from(to.1) - i64::from(from.1),
        );
        if x * x + y * y < STEP * STEP {
            return 0;
        }
        self.at = Some(to);
        self.rest += screens.iter().map(|s| s.part(from, to)).sum::<f64>();
        let whole = self.rest.floor().max(0.);
        self.rest -= whole;
        whole as u64
    }

    /// It is somewhere else the next time, and how it came there is not known.
    pub fn lets_go(&mut self) {
        self.at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 600 by 340 mm, and beside it one with twice as many pixels to the inch.
    fn two() -> [Ground; 2] {
        [
            Ground::new([0, 0, 2560, 1440], (597, 336), 1.),
            Ground::new([2560, 0, 6400, 2160], (448, 252), 2.),
        ]
    }

    fn goes(path: &mut Path, all: impl IntoIterator<Item = (f64, f64)>, on: &[Ground]) -> f64 {
        let all = all.into_iter();
        all.map(|(x, y)| path.moves((x.round() as i32, y.round() as i32), on))
            .sum::<u64>() as f64
            / 1000.
    }

    fn is_near(is: f64, should: f64) {
        assert!((is - should).abs() <= should * 0.05, "{is} of {should} mm");
    }

    /// AS-REQ-312, whatever way it goes.
    #[test]
    fn it_is_as_long_as_it_is() {
        let screens = two();
        let mm = 597. / 2560.;
        let line = |n: i32| (100. + f64::from(n) * 2., 100. + f64::from(n));
        let is = goes(&mut Path::default(), (0..600).map(line), &screens);
        is_near(is, 599. * 5f64.sqrt() * mm);
        for (wide, steps) in [(300., 4000), (40., 900)] {
            let round = |n: i32| {
                let at = f64::from(n) / f64::from(steps) * std::f64::consts::TAU;
                (1000. + wide * at.cos(), 700. + wide * at.sin())
            };
            let is = goes(&mut Path::default(), (0..=steps).map(round), &screens);
            is_near(is, std::f64::consts::TAU * wide * mm);
        }
        // To and fro: what goes back is as long as what goes there.
        let fro = |n: i32| (1000. + f64::from((n % 200 - 100).abs()), 50.);
        let is = goes(&mut Path::default(), (0..=2000).map(fro), &screens);
        is_near(is, 2000. * mm);
    }

    /// AS-EDGE-310.
    #[test]
    fn each_screen_has_its_own_lengths() {
        let screens = two();
        let across = |n: i32| (f64::from(n) * 50., 500.);
        let is = goes(&mut Path::default(), (0..128).map(across), &screens);
        is_near(is, 597. + 448. * (127. * 50. - 2560.) / 3840.);
        // In one step it is the same, and what is between two screens that do not touch is nothing.
        let once = Path::default().after((0, 500), (6350, 500), &screens);
        is_near(once as f64 / 1000., is);
        let apart = [
            screens[0],
            Ground {
                left: 9000,
                right: 12840,
                ..screens[1]
            },
        ];
        let gone = Path::default().after((2559, 500), (9000, 500), &apart);
        assert!(gone < 1000, "{gone}");
        // Along the edge it is only on one of them.
        let edge = Path::default().after((2560, 0), (2560, 1000), &screens);
        is_near(edge as f64 / 1000., 1000. * 252. / 2160.);
    }

    impl Path {
        fn after(mut self, from: (i32, i32), to: (i32, i32), on: &[Ground]) -> u64 {
            self.moves(from, on);
            self.moves(to, on)
        }
    }

    /// AS-REQ-313.
    #[test]
    fn one_that_does_not_say_its_size_has_the_usual() {
        let edges = [0, 0, 1920, 1080];
        for size in [(0, 0), (-1, 5), (16, 9), (100_000, 50_000), (508, 20)] {
            let of = Ground::new(edges, size, 1.5);
            assert_eq!(
                (of.across, of.down),
                (25_400. / 144., 25_400. / 144.),
                "{size:?}"
            );
        }
        let of = Ground::new(edges, (508, 286), 1.5);
        assert!((of.across - 264.6).abs() < 0.1 && (of.down - 264.8).abs() < 0.1);
        assert!(Ground::new([0; 4], (0, 0), 0.).across.is_finite());
    }

    #[test]
    fn a_jump_is_no_way() {
        let screens = two();
        let mut path = Path::default();
        assert_eq!(path.moves((10, 10), &screens), 0);
        path.lets_go();
        assert_eq!(path.moves((2000, 1000), &screens), 0);
        assert_eq!(path.moves((2001, 1000), &screens), 0, "it only trembles");
        assert!(path.moves((2010, 1000), &screens) > 0);
        let far = path.moves((i32::MAX, i32::MIN), &screens);
        assert!(far < 1_000_000);
    }
}

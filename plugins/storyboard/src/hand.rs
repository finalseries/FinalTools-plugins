//! A hand that shakes. The line does not go where the hand is but follows it, so what is smaller than its reach is lost on
//! the way. How fast the hand is, and how often a tablet tells of it, make no difference: only the way counts.

use lang::Text;

use crate::board::Dot;

/// How far the line is behind the hand, in pixels of the window: the hand shakes as much whatever size the page has.
pub const REACH: [(Text, f32); 4] = [
    (Text::new("关", "Off"), 0.),
    (Text::new("弱", "Low"), 6.),
    (Text::new("中", "Medium"), 14.),
    (Text::new("强", "High"), 32.),
];

pub struct Hand {
    /// Where it is, and where the line is.
    pub at: Dot,
    line: Dot,
}

impl Hand {
    pub fn new(at: Dot) -> Hand {
        Hand { at, line: at }
    }

    /// The hand is here now, and its line at the place that is returned. `reach` is in the units of the places.
    pub fn go(&mut self, to: Dot, reach: f32) -> Dot {
        let way = to.far(self.at);
        self.at = to;
        let part = if reach > 0. {
            1. - (-way / reach).exp()
        } else {
            1.
        };
        let near = |from: f32, to: f32| from + (to - from) * part;
        self.line = Dot {
            x: near(self.line.x, to.x),
            y: near(self.line.y, to.y),
            p: near(self.line.p, to.p),
        };
        self.line
    }

    /// Both are here.
    pub fn jump(&mut self, to: Dot) {
        *self = Hand::new(to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line of 600 pixels that shakes by 3 to each side about every 15, told of every `step` pixels.
    fn drawn(reach: f32, step: f32) -> Vec<Dot> {
        let at = |x: f32| Dot {
            x,
            y: 3. * (x / 2.4).sin(),
            p: 0.5,
        };
        let mut hand = Hand::new(at(0.));
        let steps = 1..=(600. / step) as usize;
        steps.map(|n| hand.go(at(n as f32 * step), reach)).collect()
    }

    fn shakes(line: &[Dot]) -> f32 {
        line.iter().fold(0., |most, d| most.max(d.y.abs()))
    }

    #[test]
    fn the_more_it_reaches_the_less_the_line_shakes() {
        let all = REACH.map(|(_, reach)| shakes(&drawn(reach, 1.)));
        assert!(all[0] > 2.9, "{all:?}");
        assert!(all.windows(2).all(|two| two[1] < two[0] * 0.7), "{all:?}");
        // The line is not far behind.
        for (_, reach) in REACH {
            let end = drawn(reach, 1.).last().unwrap().x;
            assert!((600. - reach - 1.0..=600.).contains(&end), "{reach}: {end}");
        }
    }

    #[test]
    fn a_tablet_that_tells_more_often_draws_the_same() {
        let (few, many) = (drawn(14., 1.), drawn(14., 0.25));
        for (n, dot) in few.iter().enumerate() {
            assert!(dot.far(many[n * 4 + 3]) < 0.8, "{n}");
        }
    }

    #[test]
    fn without_any_the_line_is_where_the_hand_is() {
        let mut hand = Hand::new(Dot::default());
        let to = Dot {
            x: 0.2,
            y: -0.1,
            p: 0.9,
        };
        assert_eq!(hand.go(to, 0.), to);
        // A hand that rests changes nothing.
        assert_eq!(hand.go(to, 14.), to);
    }
}

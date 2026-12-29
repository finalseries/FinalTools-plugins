//! Where things are in the window, worked out from its size and from what is to be seen. The picture is as large as it can
//! be, the line below it is never covered, and the row of shots is always at the very bottom.

use crate::board::WIDE;
use crate::sheet::Area;

/// How high the row of shots is without any sounds, and how much of it is seen while somebody draws.
pub(super) const ROW: f32 = 112.;
const PEEK: f32 = 28.;
/// Left of the picture are the pens, and below them the button that plays.
pub(super) const LEFT: f32 = 80.;
/// The line below the picture.
const STRIP: f32 = 40.;
/// Between the shots on the wall, in pixels when they are as large as the one that is drawn on. Below each stands what it is.
const GAP: (f32, f32) = (44., 150.);
/// Between a shot and the ones beside it.
const NEAR: f32 = 26.;

/// What is seen of the board.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Skin {
    #[default]
    One,
    /// The shots before and after it, too.
    Near,
    /// A list of all shots beside it.
    List,
    /// All shots.
    Wall,
}

/// Where the shot that is worked on is: how far its corner is from the window's, and how large a unit of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct View {
    pub x: f32,
    pub y: f32,
    pub k: f32,
}

impl View {
    /// On the way to another one, from 0 to 1. It comes nearer evenly, and what is in the middle of it all stays there.
    pub fn to(self, to: View, t: f32) -> View {
        let k = self.k * (to.k / self.k).powf(t);
        let far = to.k - self.k;
        let part = if far.abs() < 1e-5 {
            t
        } else {
            (k - self.k) / far
        };
        View {
            x: self.x + (to.x - self.x) * part,
            y: self.y + (to.y - self.y) * part,
            k,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Frame {
    pub w: f32,
    pub h: f32,
    pub ratio: f32,
    pub skin: Skin,
    /// The row of shots stays up while the film runs, and on the wall.
    pub open: bool,
    pub runs: bool,
    /// The sounds are put where they belong. The row is up then.
    pub mixes: bool,
    /// How far up the row is now, from 0 to 1, and how high it is.
    pub up: f32,
    pub row: f32,
}

impl Frame {
    /// How wide the list is.
    pub fn panel(&self) -> f32 {
        match self.skin {
            Skin::List => (self.w * 0.37).min(372.),
            _ => 0.,
        }
    }

    /// Whether the row is to be up without anybody pointing at it.
    pub fn raised(&self) -> bool {
        self.mixes || self.open && (self.runs && self.skin != Skin::List || self.skin == Skin::Wall)
    }

    /// From where to where the picture may be, and how high all that is below it.
    fn room(&self) -> (f32, f32, f32) {
        let foot = match self.skin {
            Skin::List => 24.,
            _ if self.mixes || self.runs && self.open => self.row + 52.,
            _ => 80.,
        };
        let (left, right) = match self.skin {
            Skin::Near => ((self.w * 0.13).max(LEFT), self.w * 0.13),
            _ => (LEFT, 12.),
        };
        (left, self.w - right - self.panel(), foot)
    }

    /// The picture when all of it is seen. The names at the top may lie on it, the line below never does.
    pub fn stage(&self) -> Area {
        let (left, right, foot) = self.room();
        let w = (right - left)
            .min((self.h - 10. - foot) * self.ratio)
            .max(20.);
        let h = w / self.ratio;
        let free = self.h - 56. - foot;
        Area {
            x: left + (right - left - w) / 2.,
            y: if h <= free {
                56. + (free - h) / 2.
            } else {
                self.h - foot - h
            },
            w,
            h,
        }
    }

    pub fn row(&self) -> Area {
        let below = PEEK + (self.row - PEEK) * self.up;
        Area {
            x: LEFT,
            y: self.h - below,
            w: self.w - LEFT,
            h: self.row,
        }
    }

    /// The line below the picture. It does not move when the film begins and the picture becomes smaller.
    pub fn strip(&self) -> Area {
        let (left, right, _) = self.room();
        let wide = match self.skin {
            Skin::Wall => right - left,
            _ => (right - left).min((self.h - 90.) * self.ratio),
        };
        let x = left + (right - left - wide) / 2.;
        let least = self.w / 2. - 420.;
        let from = x.min(least).max(LEFT);
        let to = self.w - (self.w - x - wide).min(least).max(12.);
        Area {
            x: from,
            y: self.row().y - 2. - STRIP,
            w: to - from,
            h: STRIP,
        }
    }

    /// Where the pens begin.
    pub fn pens(&self) -> f32 {
        let stage = self.stage();
        let middle = match self.skin {
            Skin::Wall => self.h / 2. - 30.,
            _ => stage.y + stage.h.min(self.h - 160.) / 2.,
        };
        (middle - 175.).min(self.h - 470.).max(56.)
    }

    /// How high the wall is.
    fn wall(&self) -> f32 {
        self.h - if self.open { self.row + 112. } else { 144. }
    }

    /// How much smaller the shots are on the wall, and how many stand next to each other. There is one place more than there
    /// are shots, for a new one. They are never too small to be told apart: then the wall is larger than the window.
    fn lane(&self, shots: usize) -> (f32, usize) {
        let (n, w, h) = (shots + 1, self.w - 122., self.wall());
        let stage = self.stage();
        let least = (190. / stage.w).min(1.);
        let (wide, high) = (stage.w + GAP.0, stage.h + GAP.1);
        let fits = |across: usize| {
            let down = n.div_ceil(across) as f32;
            let k = (w / (across as f32 * wide - GAP.0)).min((h - 36.) / (down * high - GAP.1));
            (k.min(0.6), across)
        };
        let best = (1..10).map(fits).fold(
            (0., 1),
            |best, next| {
                if next.0 > best.0 {
                    next
                } else {
                    best
                }
            },
        );
        if best.0 < least {
            let across = ((w / least + GAP.0) / wide).floor().max(1.);
            return (least, across as usize);
        }
        best
    }

    /// How far a shot is from another one, in the units of a picture.
    pub fn apart(&self, wall: bool, from: usize, to: usize, shots: usize) -> (f32, f32) {
        let stage = self.stage();
        let unit = WIDE / stage.w;
        if !wall {
            return ((to as f32 - from as f32) * (stage.w + NEAR) * unit, 0.);
        }
        let across = self.lane(shots).1;
        let off = |of: fn(usize, usize) -> usize| of(to, across) as f32 - of(from, across) as f32;
        (
            off(|n, across| n % across) * (stage.w + GAP.0) * unit,
            off(|n, across| n / across) * (stage.h + GAP.1) * unit,
        )
    }

    /// Where the shot that is worked on is when nobody has moved anything.
    pub fn home(&self, shot: usize, shots: usize) -> View {
        let stage = self.stage();
        if self.skin != Skin::Wall {
            return View {
                x: stage.x,
                y: stage.y,
                k: stage.w / WIDE,
            };
        }
        let (k, across) = self.lane(shots);
        let down = (shots + 1).div_ceil(across) as f32;
        let (wide, high) = (stage.w + GAP.0, stage.h + GAP.1);
        let room = self.wall();
        let (w, h) = (
            (across as f32 * wide - GAP.0) * k,
            (down * high - GAP.1) * k + 34.,
        );
        let above = (shot / across) as f32 * high * k;
        let y = if h > room {
            // The shot is in the middle, as far as the wall goes.
            (room / 2. - stage.h * k / 2. - above).clamp(room - h, 0.)
        } else {
            (room - h) / 2.
        };
        View {
            x: 94. + (self.w - 122. - w) / 2. + (shot % across) as f32 * wide * k,
            y: 60. + y + above,
            k: k * stage.w / WIDE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::RATIOS;

    fn all() -> impl Iterator<Item = Frame> {
        let sizes = [(1000., 640.), (1400., 613.), (1400., 880.), (2560., 1400.)];
        let skins = [Skin::One, Skin::Near, Skin::List, Skin::Wall];
        sizes.into_iter().flat_map(move |(w, h)| {
            skins.into_iter().flat_map(move |skin| {
                RATIOS.into_iter().flat_map(move |(_, ratio)| {
                    [(false, 0.), (true, 1.)].map(|(runs, up)| Frame {
                        w,
                        h,
                        ratio,
                        skin,
                        open: true,
                        runs,
                        mixes: false,
                        up,
                        row: ROW,
                    })
                })
            })
        })
    }

    #[test]
    fn the_line_below_never_lies_on_the_picture() {
        for f in all().filter(|f| f.skin != Skin::List) {
            let (stage, strip) = (f.stage(), f.strip());
            assert!(stage.y + stage.h <= strip.y, "{f:?}");
            assert!(stage.x >= LEFT && stage.x + stage.w <= f.w);
            assert!(stage.y >= 9.9 && (stage.w / stage.h - f.ratio).abs() < 0.001);
            assert!(strip.x >= LEFT && strip.w >= 780., "{f:?} {strip:?}");
            assert!(strip.y + strip.h <= f.row().y);
        }
    }

    #[test]
    fn the_sounds_leave_room_for_the_picture() {
        for f in all().filter(|f| f.skin == Skin::One && !f.runs) {
            let row = ROW + 200. + 52.;
            let f = Frame {
                mixes: true,
                up: 1.,
                row,
                ..f
            };
            let (stage, strip) = (f.stage(), f.strip());
            assert!(f.raised() && stage.h > 40. && f.row().y == f.h - row);
            assert!(stage.y + stage.h <= strip.y && stage.y >= 9.9, "{f:?}");
        }
    }

    #[test]
    fn the_list_is_beside_the_picture() {
        for f in all().filter(|f| f.skin == Skin::List) {
            let stage = f.stage();
            assert!(stage.x + stage.w <= f.w - f.panel(), "{f:?}");
            assert!(stage.y + stage.h <= f.h);
        }
    }

    #[test]
    fn a_film_leaves_the_picture_as_large_as_it_can() {
        let mut f = all().next().unwrap();
        let still = f.stage();
        f.runs = true;
        assert!(f.raised() && f.stage().h < still.h);
        f.open = false;
        assert_eq!((f.raised(), f.stage()), (false, still));
    }

    #[test]
    fn the_wall_has_a_place_for_every_shot() {
        for f in all().filter(|f| f.skin == Skin::Wall) {
            for shots in [1, 5, 12, 40, 300] {
                let stage = f.stage();
                for shot in [0, shots / 2, shots - 1] {
                    let v = f.home(shot, shots);
                    let wide = v.k * WIDE;
                    assert!(wide >= 189.9f32.min(stage.w), "{f:?} {shots}");
                    // Where it is worked on is seen, and so is the first one of a wall that fits.
                    assert!(v.x >= LEFT && v.x + wide <= f.w, "{f:?} {shots} {v:?}");
                    assert!(
                        v.y >= 59.9 && v.y + wide / f.ratio <= f.h - 100.,
                        "{f:?} {v:?}"
                    );
                }
                let at: Vec<_> = (0..=shots).map(|n| f.apart(true, 0, n, shots)).collect();
                for (n, a) in at.iter().enumerate() {
                    for b in &at[n + 1..] {
                        let (x, y) = ((a.0 - b.0).abs(), (a.1 - b.1).abs());
                        assert!(x > WIDE || y > WIDE / f.ratio);
                    }
                }
            }
        }
    }

    #[test]
    fn a_flight_begins_and_ends_where_it_should() {
        let (a, b) = (
            View {
                x: 10.,
                y: 20.,
                k: 1.2,
            },
            View {
                x: 300.,
                y: 90.,
                k: 0.2,
            },
        );
        for (t, want) in [(0., a), (1., b)] {
            let v = a.to(b, t);
            let near = |a: f32, b: f32| (a - b).abs() < 0.01;
            assert!(near(v.x, want.x) && near(v.y, want.y) && near(v.k, want.k));
        }
        let same = View { k: 1.2, ..b };
        assert!((a.to(same, 0.5).x - 155.).abs() < 0.01);
    }
}

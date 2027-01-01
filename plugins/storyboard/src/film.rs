//! The board as a film: how long each shot is there, and what the camera sees of its picture meanwhile.

use crate::board::{Board, Dot, Mark, Picture, Shot, Slot, WIDE};
use crate::marks;
use crate::sheet::Area;

/// How long a shot is there of which nobody has said how long it is, in tenths of a second.
const GUESS: u32 = 20;

/// How long a shot is, in tenths of a second.
pub fn long(shot: &Shot) -> u32 {
    if shot.time == 0 {
        GUESS
    } else {
        shot.time
    }
}

/// A shot, when it begins and how long it is, in tenths of a second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Take {
    pub shot: usize,
    pub from: u32,
    pub long: u32,
}

/// All shots with something in them, one after the other. `held` is one that has another length for now.
pub fn takes(board: &Board, held: Option<(usize, u32)>) -> Vec<Take> {
    let mut from = 0;
    let shots = board.shots.iter().enumerate().filter(|(_, s)| !s.blank());
    let take = |(shot, s): (usize, &std::sync::Arc<crate::board::Shot>)| {
        let long = held.filter(|h| h.0 == shot).map_or(long(s), |h| h.1);
        let take = Take { shot, from, long };
        from += long;
        take
    };
    shots.map(take).collect()
}

/// Where in the film a second is: the take, and how much of it is over, from 0 to 1. At the end it is the last one.
pub fn at(takes: &[Take], second: f32) -> Option<(Take, f32)> {
    let tenth = second * 10.;
    let next = takes.partition_point(|t| t.from as f32 <= tenth);
    let take = *takes.get(next.saturating_sub(1))?;
    let over = (tenth - take.from as f32) / take.long as f32;
    Some((take, over.clamp(0., 1.)))
}

/// How long all of it is, in seconds.
pub fn whole(takes: &[Take]) -> f32 {
    takes.last().map_or(0., |t| (t.from + t.long) as f32 / 10.)
}

fn two(board: &Board, shot: usize) -> bool {
    !board.shot(shot).last.blank()
}

/// The picture that is there when so much of a shot is over.
pub fn picture(board: &Board, shot: usize, over: f32) -> Slot {
    let last = two(board, shot) && (over >= 0.5 || board.shot(shot).first.blank());
    Slot { shot, last }
}

/// What the camera sees of the picture, in its units. It is never more than all of it.
pub fn seen(board: &Board, shot: usize, over: f32, long: f32) -> Area {
    // One language: what the files have, here and below.
    // Where it goes is in the two pictures.
    let still = two(board, shot);
    let shot = board.shot(shot);
    let how = if still { "固定" } else { shot.way };
    moves(how, &shot.first, board.ratio(), over, long)
}

/// What a camera sees of a picture that moves like this.
pub fn moves(how: &str, picture: &Picture, ratio: f32, over: f32, long: f32) -> Area {
    let all = Eye {
        x: WIDE / 2.,
        y: 0.,
        w: WIDE,
    };
    // One language: `WAYS`.
    // It rests for a moment at both ends.
    let t = ((over - 0.08) / 0.84).clamp(0., 1.);
    let t = t * t * (3. - 2. * t);
    if how == "手持" {
        let second = over * long;
        let wave = |a: f32, b: f32| (second * a).sin() * 0.6 + (second * b).sin() * 0.4;
        let eye = Eye {
            x: WIDE / 2. + wave(2.3, 5.1) * 22.,
            y: wave(3.1, 6.7) * 14.,
            w: WIDE * 0.93,
        };
        return eye.area(ratio);
    }
    let (from, to) = way(how, picture, all, ratio);
    from.to(to, t).area(ratio)
}

/// How near the camera comes at most.
pub fn nearest(board: &Board, shot: usize, long: f32) -> f32 {
    let ends = [0., 1.].map(|over| seen(board, shot, over, long).w);
    WIDE / ends[0].min(ends[1])
}

/// The middle of what is seen, and how wide it is.
#[derive(Clone, Copy, Debug)]
struct Eye {
    x: f32,
    y: f32,
    w: f32,
}

impl Eye {
    fn to(self, to: Eye, t: f32) -> Eye {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Eye {
            x: mix(self.x, to.x),
            y: mix(self.y, to.y),
            w: mix(self.w, to.w),
        }
    }

    /// It in the picture, which it does not leave.
    fn area(self, ratio: f32) -> Area {
        let w = self.w.clamp(WIDE / 8., WIDE);
        let (h, high) = (w / ratio, WIDE / ratio);
        Area {
            x: (self.x - w / 2.).clamp(0., WIDE - w),
            y: (self.y - h / 2.).clamp(-high / 2., high / 2. - h),
            w,
            h,
        }
    }
}

/// Where the camera begins and ends.
// One language: these are `WAYS`.
fn way(way: &str, picture: &Picture, all: Eye, ratio: f32) -> (Eye, Eye) {
    if way == "固定" {
        return (all, all);
    }
    // What is framed is what it sees at the end, or on its way from one frame to another.
    let frames = picture.marks.iter().filter(|m| marks::stays(m));
    let mut frames = frames.filter_map(|m| match &**m {
        Mark::Frame(a, b) => Some(Eye {
            x: (a.x + b.x) / 2.,
            y: (a.y + b.y) / 2.,
            w: (a.x - b.x).abs().max((a.y - b.y).abs() * ratio),
        }),
        _ => None,
    });
    match (frames.next(), frames.next_back()) {
        (Some(from), Some(to)) => return (from, to),
        (Some(from), None) if way == "拉" => return (from, all),
        (Some(to), None) => return (all, to),
        (None, _) => {}
    }
    let eye = |x: f32, y: f32, w: f32| Eye {
        x: WIDE * x,
        y: WIDE / ratio * y,
        w: WIDE * w,
    };
    // One language: `WAYS`, again.
    // A camera that turns sees less than all, for there is nothing beside the picture.
    let go = |x: f32, y: f32| {
        let (x, y) = (x * 0.1, y * 0.1);
        (eye(0.5 - x, -y, 0.8), eye(0.5 + x, y, 0.8))
    };
    match way {
        "推" => (all, eye(0.5, 0., 0.75)),
        "拉" => (eye(0.5, 0., 0.75), all),
        "左摇" | "左移" => go(-1., 0.),
        "右摇" | "右移" => go(1., 0.),
        "上摇" | "升" => go(0., -1.),
        "下摇" | "降" => go(0., 1.),
        "跟" => {
            // Along with whoever goes there.
            let (x, y) = follows(picture).unwrap_or((1., 0.));
            go(x, y)
        }
        // A picture has no other side: this is only a hint of it.
        "环绕" => (eye(0.4, 0., 0.8), eye(0.6, 0., 0.7)),
        _ => (all, all),
    }
}

/// The way of the first who goes somewhere, 1 long.
fn follows(picture: &Picture) -> Option<(f32, f32)> {
    let mut all = picture.marks.iter().filter(|m| marks::stays(m));
    let (from, to): (Dot, Dot) = all.find_map(|m| match &**m {
        Mark::Subject(dots) => Some((*dots.first()?, *dots.last()?)),
        _ => None,
    })?;
    let far = to.far(from);
    (far > 1.).then(|| ((to.x - from.x) / far, (to.y - from.y) / far))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{RATIOS, WAYS};
    use std::sync::Arc;

    fn dot(x: f32, y: f32) -> Dot {
        Dot { x, y, p: 0.5 }
    }

    fn with(way: &'static str, marks: Vec<Mark>) -> Board {
        let mut board = Board::default();
        let shot = board.shot_mut(0);
        shot.way = way;
        shot.time = 30;
        board.picture_mut(Slot::default()).marks = marks.into_iter().map(Arc::new).collect();
        board
    }

    #[test]
    fn shots_come_one_after_the_other_and_blank_ones_do_not() {
        let mut board = Board::default();
        board.shot_mut(0).time = 15;
        board.shot_mut(2).act = "x".into();
        board.shot_mut(3).time = 5;
        board.shot_mut(6);
        let all = takes(&board, None);
        let short: Vec<_> = all.iter().map(|t| (t.shot, t.from, t.long)).collect();
        assert_eq!(short, [(0, 0, 15), (2, 15, 20), (3, 35, 5)]);
        assert_eq!(whole(&all), 4.);
        for (second, shot, over) in [
            (0., 0, 0.),
            (0.75, 0, 0.5),
            (1.5, 2, 0.),
            (3.6, 3, 0.2),
            (4., 3, 1.),
            (99., 3, 1.),
        ] {
            let (take, is) = at(&all, second).unwrap();
            assert_eq!(take.shot, shot, "{second}");
            assert!((is - over).abs() < 1e-4, "{second}: {is}");
        }
        assert_eq!(at(&[], 1.), None);
        assert_eq!(whole(&[]), 0.);
        // One that is held has its length for now, and the next ones move.
        let held = takes(&board, Some((2, 40)));
        assert_eq!((held[1].long, held[2].from), (40, 55));
    }

    #[test]
    fn the_camera_goes_where_it_is_said_to() {
        let ends = |way| {
            let board = with(way, Vec::new());
            [0., 1.].map(|t| seen(&board, 0, t, 3.))
        };
        let middle = |a: Area| (a.x + a.w / 2., a.y + a.h / 2.);
        for way in ["", "固定"] {
            let [a, b] = ends(way);
            assert_eq!((a, a.w), (b, WIDE), "{way}");
        }
        let [a, b] = ends("推");
        assert!(a.w == WIDE && b.w < a.w);
        assert_eq!(ends("拉"), [b, a]);
        for (way, x, y) in [
            ("左摇", -1., 0.),
            ("左移", -1., 0.),
            ("右摇", 1., 0.),
            ("右移", 1., 0.),
            ("上摇", 0., -1.),
            ("升", 0., -1.),
            ("下摇", 0., 1.),
            ("降", 0., 1.),
            ("跟", 1., 0.),
        ] {
            let [a, b] = ends(way).map(middle);
            let sign = |v: f32| if v.abs() < 1. { 0. } else { v.signum() };
            assert_eq!((sign(b.0 - a.0), sign(b.1 - a.1)), (x, y), "{way}");
        }
        // Whoever goes to the left is followed there.
        let board = with(
            "跟",
            vec![Mark::Subject(vec![dot(700., 0.), dot(200., 0.)])],
        );
        assert!(seen(&board, 0, 1., 3.).x < seen(&board, 0, 0., 3.).x);
    }

    #[test]
    fn the_camera_ends_at_what_is_framed() {
        let near = Mark::Frame(dot(700., 100.), dot(500., 0.));
        let far = Mark::Frame(dot(100., -200.), dot(500., 25.));
        let ends = |way, marks| {
            let board = with(way, marks);
            [0., 1.].map(|t| seen(&board, 0, t, 3.))
        };
        let [a, b] = ends("推", vec![near.clone()]);
        assert_eq!(a.w, WIDE);
        assert!(
            (b.w - 200.).abs() < 0.1 && (b.x - 500.).abs() < 0.1,
            "{b:?}"
        );
        assert_eq!(ends("", vec![near.clone()]), [a, b]);
        assert_eq!(ends("拉", vec![near.clone()]), [b, a]);
        let [c, d] = ends("右摇", vec![far, near.clone()]);
        assert!(
            (c.w - 400.).abs() < 0.1 && (c.y + 200.).abs() < 0.1,
            "{c:?}"
        );
        assert_eq!(d, b);
        let [a, b] = ends("固定", vec![near]);
        assert_eq!(a, b);
    }

    #[test]
    fn it_never_sees_what_is_beside_the_picture() {
        let odd = Mark::Frame(dot(-300., -900.), dot(1200., 40.));
        for (ratio, (_, r)) in RATIOS.iter().enumerate() {
            for way in WAYS {
                for marks in [Vec::new(), vec![odd.clone()]] {
                    let mut board = with(way, marks);
                    board.ratio = ratio;
                    for step in 0..=40 {
                        let a = seen(&board, 0, step as f32 / 40., 8.);
                        let high = WIDE / r / 2. + 0.01;
                        let inside = a.x >= 0. && a.x + a.w <= WIDE + 0.01;
                        assert!(inside && a.y >= -high && a.y + a.h <= high, "{way} {a:?}");
                        assert!((a.w / a.h - r).abs() < 0.01);
                    }
                }
            }
        }
    }

    #[test]
    fn the_last_picture_comes_after_the_first() {
        let mut board = with("推", Vec::new());
        let slot = |last| Slot { shot: 0, last };
        let line = Arc::new(Mark::Camera(dot(0., 0.), dot(300., 0.)));
        board.picture_mut(slot(false)).marks.push(line.clone());
        assert_eq!(picture(&board, 0, 0.9), slot(false));
        board.picture_mut(slot(true)).marks.push(line);
        assert_eq!(picture(&board, 0, 0.2), slot(false));
        assert_eq!(picture(&board, 0, 0.9), slot(true));
        assert_eq!(seen(&board, 0, 1., 3.).w, WIDE);
        board.picture_mut(slot(false)).marks.clear();
        assert_eq!(picture(&board, 0, 0.2), slot(true));
    }
}

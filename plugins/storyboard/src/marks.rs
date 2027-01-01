//! What the arrows and frames look like, in units of the picture. The screen and the copy both fill and draw this.

use lang::{tr, trf};

use crate::board::{Depth, Dot, Light, Mark, Note, WIDE};
use crate::ink;
use crate::sheet::{about, Area, BLUE, RED};

pub enum Piece {
    /// Filled, and how much of it is seen.
    Fill(Vec<(f32, f32)>, u32, f32),
    /// Drawn this wide, and closed.
    Line(Vec<(f32, f32)>, f32, u32, bool),
}

/// Shorter than this it was a slip of the pen.
pub const SHORT: f32 = 20.;

/// Whether it is large enough to stay.
pub fn stays(mark: &Mark) -> bool {
    match mark {
        Mark::Stroke(stroke) => !stroke.dots.is_empty(),
        // A tap is enough for one ([`aimed`]).
        Mark::Light(_) => true,
        Mark::Camera(a, b) => b.far(*a) >= SHORT,
        Mark::Subject(dots) => {
            let long: f32 = dots.windows(2).map(|d| d[1].far(d[0])).sum();
            long >= SHORT
        }
        Mark::Frame(a, b) => (a.x - b.x).abs() >= SHORT && (a.y - b.y).abs() >= SHORT,
        Mark::Words(note) => !note.text.trim().is_empty(),
    }
}

/// How the camera moves when such a mark is drawn, the likelier way first.
pub fn ways(mark: &Mark) -> Option<[&'static str; 2]> {
    // One language: each is one of `WAYS`.
    Some(match mark {
        Mark::Frame(..) => ["推", "拉"],
        Mark::Camera(a, b) => {
            let (x, y) = (b.x - a.x, b.y - a.y);
            match (x.abs() > y.abs(), x > 0., y > 0.) {
                (true, true, _) => ["右摇", "右移"],
                (true, false, _) => ["左摇", "左移"],
                (false, _, true) => ["下摇", "降"],
                (false, _, false) => ["上摇", "升"],
            }
        }
        _ => return None,
    })
}

/// Strokes have none: they are pixels ([`crate::ink`]). Nor have words, which are letters.
pub fn pieces(mark: &Mark) -> Vec<Piece> {
    if !stays(mark) {
        return Vec::new();
    }
    match mark {
        Mark::Stroke(_) | Mark::Words(_) => Vec::new(),
        Mark::Light(light) => sun(light, 1.),
        Mark::Camera(a, b) => camera(*a, *b),
        Mark::Subject(dots) => subject(dots),
        Mark::Frame(a, b) => frame(*a, *b),
    }
}

/// What is written with a mark, in a picture that is so `high`.
pub fn note(mark: &Mark, high: f32) -> Option<Note> {
    match mark {
        Mark::Words(note) => Some(note.clone()),
        Mark::Light(light) => label(light, 1., high),
        _ => None,
    }
}

/// Where the letters of a note stand.
pub fn base(note: &Note) -> f32 {
    note.at.y + note.size * 0.36
}

/// The area a mark is in. How `wide` a note is, only the one with the font can say.
pub fn area(mark: &Mark, wide: impl Fn(&Note) -> f32) -> Area {
    let around = |dots: &[Dot], more: f32| {
        let side = |of: fn(&Dot) -> f32| {
            let all = || dots.iter().map(of);
            let least = all().fold(f32::MAX, f32::min) - more;
            (least, all().fold(f32::MIN, f32::max) + more - least)
        };
        let ((x, w), (y, h)) = (side(|d| d.x), side(|d| d.y));
        Area { x, y, w, h }
    };
    match mark {
        Mark::Stroke(s) => around(&s.dots, s.width),
        Mark::Light(l) => around(&[l.sun, l.to], 34.),
        Mark::Camera(a, b) => around(&[*a, *b], (b.far(*a) / 3.).min(34.)),
        Mark::Subject(dots) => around(dots, 17.),
        Mark::Frame(a, b) => around(&[*a, *b], 0.),
        Mark::Words(note) => Area {
            x: note.at.x,
            y: note.at.y - note.size * 0.65,
            w: wide(note),
            h: note.size * 1.3,
        },
    }
}

/// Whether a mark is meant by a press there, which may be off by so much. A frame is held at its edges, for it goes around
/// what else there is.
pub fn meant(mark: &Mark, at: Dot, off: f32, wide: impl Fn(&Note) -> f32) -> bool {
    let near = |dots: &[Dot], half: f32| dots.windows(2).any(|d| gap(at, d[0], d[1]) <= half + off);
    match mark {
        Mark::Stroke(_) => false,
        Mark::Light(light) => grip(light, at, off / 8.).is_some(),
        Mark::Camera(a, b) => near(&[*a, *b], (b.far(*a) / 6.).min(17.)),
        Mark::Subject(dots) => near(dots, 4.),
        Mark::Frame(a, b) => {
            let (right, left) = (Dot { y: a.y, ..*b }, Dot { y: b.y, ..*a });
            near(&[*a, right, *b, left, *a], 2.)
        }
        Mark::Words(_) => {
            let Area { x, y, w, h } = area(mark, wide);
            let more = Area {
                x: x - off,
                y: y - off,
                w: w + off * 2.,
                h: h + off * 2.,
            };
            more.has(at.x, at.y)
        }
    }
}

/// How far a place is from a line between two others.
pub fn gap(at: Dot, a: Dot, b: Dot) -> f32 {
    let (x, y) = (b.x - a.x, b.y - a.y);
    let long = (x * x + y * y).max(0.01);
    let t = (((at.x - a.x) * x + (at.y - a.y) * y) / long).clamp(0., 1.);
    at.far(Dot {
        x: a.x + x * t,
        y: a.y + y * t,
        p: 0.,
    })
}

/// It somewhere else.
pub fn moved(mark: &Mark, (x, y): (f32, f32)) -> Mark {
    let mut mark = mark.clone();
    let to = |dot: &mut Dot| {
        dot.x += x;
        dot.y += y;
    };
    match &mut mark {
        Mark::Stroke(s) => s.dots.iter_mut().for_each(to),
        Mark::Light(l) => [&mut l.sun, &mut l.to].into_iter().for_each(to),
        Mark::Subject(dots) => dots.iter_mut().for_each(to),
        Mark::Camera(a, b) | Mark::Frame(a, b) => [a, b].into_iter().for_each(to),
        Mark::Words(note) => to(&mut note.at),
    }
    mark
}

fn camera(a: Dot, b: Dot) -> Vec<Piece> {
    let long = b.far(a);
    let (x, y) = ((b.x - a.x) / long, (b.y - a.y) / long);
    let half = (long / 6.).min(17.);
    let neck = long - half * 2.6;
    let shape = [
        (0., -half),
        (neck, -half),
        (neck, -half * 2.),
        (long, 0.),
        (neck, half * 2.),
        (neck, half),
        (0., half),
    ];
    let shape = shape.map(|(u, v)| (a.x + x * u - y * v, a.y + y * u + x * v));
    vec![
        Piece::Fill(shape.into(), 0xffffff, 0.82),
        Piece::Line(shape.into(), 5., RED, true),
    ]
}

fn subject(dots: &[Dot]) -> Vec<Piece> {
    let line = ink::curve(dots, 0, true, 8.);
    let (Some(&end), points) = (line.last(), line.iter().map(|d| (d.x, d.y))) else {
        return Vec::new();
    };
    // The head looks where the last bit of the line goes, not where the hand shook when it was lifted.
    let from = line.iter().rev().find(|d| d.far(end) >= SHORT);
    let from = from.copied().unwrap_or(line[0]);
    let far = end.far(from).max(0.01);
    let (x, y) = ((end.x - from.x) / far, (end.y - from.y) / far);
    let head = [(28., 0.), (-10., 17.), (-10., -17.)];
    let head = head.map(|(u, v)| (end.x + x * u - y * v, end.y + y * u + x * v));
    vec![
        Piece::Line(points.collect(), 8., BLUE, false),
        Piece::Fill(head.into(), BLUE, 1.),
    ]
}

fn frame(a: Dot, b: Dot) -> Vec<Piece> {
    let corners = [(a.x, a.y), (b.x, a.y), (b.x, b.y), (a.x, b.y)];
    let mut all = Vec::new();
    for n in 0..4 {
        let (from, to) = (corners[n], corners[(n + 1) % 4]);
        let long = (to.0 - from.0).abs() + (to.1 - from.1).abs();
        // As many dashes as come nearest to 18 with 12 between, and one at each corner.
        let count = ((long + 12.) / 30.).round().max(1.);
        let dash = (long - 12. * (count - 1.)) / count;
        let at = |far: f32| {
            let t = far / long;
            (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t)
        };
        for n in 0..count as usize {
            let start = n as f32 * (dash + 12.);
            let line = vec![at(start), at(start + dash)];
            all.push(Piece::Line(line, 5., RED, false));
        }
    }
    all
}

// The light.

/// A part of a light that is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Sun,
    Tip,
    /// Between them: all of it goes along.
    Shaft,
}

/// Which part of a light is meant by a press there. `pixel` is how large one is.
pub fn grip(light: &Light, at: Dot, pixel: f32) -> Option<Grip> {
    let (sun, tip) = (at.far(light.sun), at.far(light.to));
    if tip < 24. * pixel && tip <= sun {
        Some(Grip::Tip)
    } else if sun < (24. * pixel).max(30.) {
        Some(Grip::Sun)
    } else {
        (gap(at, light.sun, light.to) < 16. * pixel).then_some(Grip::Shaft)
    }
}

/// A light as it stays: a tap is enough and then it shines at the middle, the arrow is never too short, and the sun is in a
/// picture that is so `high`.
pub fn aimed(light: Light, high: f32) -> Light {
    let Light { sun, mut to, .. } = light;
    let far = to.far(sun);
    if far < 45. {
        let (x, y) = (WIDE / 2. - sun.x, -sun.y);
        let away = x.hypot(y);
        let long = (away * 0.7).min(190.);
        // In the middle it shines down.
        (to.x, to.y) = if away < 110. {
            (sun.x, sun.y + 130.)
        } else {
            (sun.x + x / away * long, sun.y + y / away * long)
        };
    } else if far < 90. {
        to.x = sun.x + (to.x - sun.x) / far * 90.;
        to.y = sun.y + (to.y - sun.y) / far * 90.;
    }
    let half = (high / 2. - 34.).max(0.);
    let x = sun.x.clamp(34., WIDE - 34.) - sun.x;
    let y = sun.y.clamp(-half, half) - sun.y;
    let by = |d: Dot| Dot {
        x: d.x + x,
        y: d.y + y,
        ..d
    };
    Light {
        sun: by(sun),
        to: by(to),
        ..light
    }
}

/// Where it comes from: one of eight sides, as -1, 0 or 1 to the right and down.
pub fn side(light: &Light) -> (i8, i8) {
    let angle = (light.sun.y - light.to.y).atan2(light.sun.x - light.to.x);
    let side = (angle / std::f32::consts::FRAC_PI_4).round() as i32;
    let sides = [
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
        (-1, -1),
        (0, -1),
        (1, -1),
    ];
    sides[side.rem_euclid(8) as usize]
}

/// The same in words. In English after “the”.
pub fn whence(light: &Light) -> &'static str {
    match side(light) {
        (1, 0) => tr!("右边", "right"),
        (1, 1) => tr!("右下方", "bottom right"),
        (-1, 1) => tr!("左下方", "bottom left"),
        (-1, 0) => tr!("左边", "left"),
        (-1, -1) => tr!("左上方", "top left"),
        (1, -1) => tr!("右上方", "top right"),
        (_, 1) => tr!("下方", "bottom"),
        _ => tr!("上方", "top"),
    }
}

/// The same for the person who draws.
pub fn read(light: &Light) -> String {
    let from = whence(light);
    match light.depth {
        Depth::Front => trf!("正面光，从{from}来", "Front light from the {from}"),
        Depth::Side => trf!("光从{from}来", "Light from the {from}"),
        Depth::Back => trf!("逆光，从{from}来", "Backlight from the {from}"),
    }
}

/// What is written beside a sun that is `z` times as large, in a picture that is so `high`.
pub fn label(light: &Light, z: f32, high: f32) -> Option<Note> {
    let text = match light.depth {
        Depth::Front => tr!("正面光", "Front Light"),
        Depth::Side => return None,
        Depth::Back => tr!("逆光", "Backlight"),
    };
    let size = 26. * z;
    let wide = about(text) * size;
    let sun = light.sun;
    // Away from the arrow, or on the other side when there is no room.
    let off = if light.to.y > sun.y + 20. { -46. } else { 46. } * z;
    let half = high / 2. - 18.;
    let y = if (sun.y + off).abs() > half {
        sun.y - off
    } else {
        sun.y + off
    };
    let least = (WIDE - 12. - wide).max(12.);
    Some(Note {
        at: Dot {
            x: (sun.x - wide / 2.).clamp(12., least),
            y: y.clamp(-half.max(0.), half.max(0.)),
            p: 0.5,
        },
        text: text.into(),
        size,
        color: crate::sheet::INK,
    })
}

/// The light of an earlier shot is a small sign at the edge it comes from, out of the way of the drawing. `k` is how many
/// pixels a unit has. Says how large the sun is, too.
pub fn sign(light: &Light, k: f32, high: f32) -> (Light, f32) {
    let z = (18. / (56. * k)).clamp(0.8, 2.8);
    let (edge, (across, down)) = (38. * z, side(light));
    let place = |least: bool, most: bool, from: f32, to: f32| match (least, most) {
        (true, _) => from + edge,
        (_, true) => to - edge,
        _ => (from + to) / 2.,
    };
    let x = place(across < 0, across > 0, 0., WIDE);
    let half = high / 2.;
    let y = place(down < 0, down > 0, -half, half);
    let far = light.to.far(light.sun).max(0.01);
    let to = |a: f32, b: f32| (b - a) / far * 100. * z;
    let sign = Light {
        sun: Dot { x, y, p: 0.5 },
        to: Dot {
            x: x + to(light.sun.x, light.to.x),
            y: y + to(light.sun.y, light.to.y),
            p: 0.5,
        },
        ..*light
    };
    (sign, z)
}

const GOLD: u32 = 0xffc933;
const BROWN: u32 = 0xb77a00;

/// A sun that is `z` times as large, and its arrow.
pub fn sun(light: &Light, z: f32) -> Vec<Piece> {
    let at = light.sun;
    let far = light.to.far(at);
    let mut all = Vec::new();
    if far > 66. * z {
        let (x, y) = ((light.to.x - at.x) / far, (light.to.y - at.y) / far);
        let (from, neck) = (38. * z, far - 24. * z);
        let shape = [
            (from, -5. * z),
            (neck, -5. * z),
            (neck, -15. * z),
            (far, 0.),
            (neck, 15. * z),
            (neck, 5. * z),
            (from, 5. * z),
        ];
        let shape = shape.map(|(u, v)| (at.x + x * u - y * v, at.y + y * u + x * v));
        all.push(Piece::Line(shape.into(), 5. * z, BROWN, true));
        all.push(Piece::Fill(shape.into(), GOLD, 1.));
    }
    // A line with round ends, from here to there.
    let bar = |from: f32, to: f32, angle: f32, half: f32| {
        let turn = std::f32::consts::FRAC_PI_2;
        let place = |n: usize| {
            let (middle, first) = if n < 7 { (to, -turn) } else { (from, turn) };
            let round = angle + first + (n % 7) as f32 / 6. * 2. * turn;
            (
                at.x + (angle.cos() * middle + round.cos() * half) * z,
                at.y + (angle.sin() * middle + round.sin() * half) * z,
            )
        };
        (0..14).map(place).collect()
    };
    for (more, color) in [(4.5, BROWN), (2.5, GOLD)] {
        let round = (0..32).map(|n| {
            let angle = n as f32 / 32. * std::f32::consts::TAU;
            let far = (13. + more) * z;
            (at.x + angle.cos() * far, at.y + angle.sin() * far)
        });
        all.push(Piece::Fill(round.collect(), color, 1.));
        for n in 0..8 {
            let angle = n as f32 * std::f32::consts::FRAC_PI_4;
            all.push(Piece::Fill(bar(21., 28., angle, more), color, 1.));
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(sun: (f32, f32), to: (f32, f32)) -> Light {
        let dot = |(x, y)| Dot { x, y, p: 0.5 };
        Light {
            sun: dot(sun),
            to: dot(to),
            depth: Depth::Side,
            on: false,
        }
    }

    #[test]
    fn a_tap_is_enough_for_a_light() {
        let at = |sun| {
            let light = aimed(light(sun, sun), 562.);
            (whence(&light), light.to.far(light.sun))
        };
        assert_eq!(at((60., -240.)).0, "左上方");
        assert!((at((60., -240.)).1 - 190.).abs() < 1.);
        assert_eq!(at((940., 0.)).0, "右边");
        assert_eq!(at((500., 10.)), ("上方", 130.));
        // A short one is longer, and the sun is in the picture.
        let made = aimed(light((-50., -400.), (-50., -340.)), 562.);
        assert_eq!((made.sun.x, made.sun.y), (34., -247.));
        assert_eq!((made.to.x, made.to.y), (34., -157.));
    }

    #[test]
    fn the_sign_of_a_light_is_at_the_edge_it_comes_from() {
        for (from, x, y) in [
            ((0., 0.), "", ""),
            ((-9., -9.), "l", "t"),
            ((9., 0.), "r", ""),
            ((0., 9.), "", "b"),
        ] {
            let light = light((400. + from.0 * 10., from.1 * 10.), (400., 1.));
            let (sign, z) = sign(&light, 1., 562.);
            assert_eq!(z, 0.8);
            assert_eq!(sign.sun.x < 100., x == "l");
            assert_eq!(sign.sun.x > 900., x == "r");
            assert_eq!(sign.sun.y < -200., y == "t" || from == (0., 0.));
            assert_eq!(sign.sun.y > 200., y == "b");
            assert_eq!(whence(&sign), whence(&light));
        }
    }

    #[test]
    fn a_light_is_held_at_its_ends_or_between() {
        let light = light((100., 0.), (400., 0.));
        let grip = |x, y| grip(&light, Dot { x, y, p: 0. }, 1.);
        assert_eq!(grip(110., 10.), Some(Grip::Sun));
        assert_eq!(grip(410., 10.), Some(Grip::Tip));
        assert_eq!(grip(250., 10.), Some(Grip::Shaft));
        assert_eq!(grip(250., 40.), None);
    }

    #[test]
    fn what_is_written_beside_a_sun_is_in_the_picture() {
        for sun in [(40., -250.), (960., 250.), (500., 0.)] {
            let light = Light {
                depth: Depth::Back,
                ..light(sun, (500., 40.))
            };
            let note = label(&light, 1., 562.).unwrap();
            assert!(note.at.x >= 12. && note.at.x + 52. <= 988.);
            assert!(note.at.y.abs() <= 263. && (note.at.y - sun.1).abs() > 30.);
            assert_eq!(read(&light).split('，').next(), Some("逆光"));
        }
    }

    #[test]
    fn slips_leave_nothing_and_the_rest_is_drawn() {
        let dot = |x, y| Dot { x, y, p: 0.5 };
        let (a, near, far) = (dot(0., 0.), dot(5., 5.), dot(300., -90.));
        for (mark, seen) in [
            (Mark::Camera(a, near), false),
            (Mark::Camera(a, far), true),
            (Mark::Frame(a, near), false),
            (Mark::Frame(a, far), true),
            (Mark::Subject(vec![a]), false),
            (Mark::Subject(vec![a, near]), false),
            (Mark::Subject(vec![a, near, far]), true),
        ] {
            assert_eq!(!pieces(&mark).is_empty(), seen, "{mark:?}");
            assert_eq!(stays(&mark), seen);
        }
    }

    #[test]
    fn a_mark_is_found_where_it_is_seen_and_goes_as_a_whole() {
        let dot = |x, y| Dot { x, y, p: 0.5 };
        let wide = |note: &Note| note.size * note.text.chars().count() as f32;
        let note = Note {
            at: dot(100., 0.),
            text: "推".into(),
            size: 40.,
            color: 0,
        };
        let (a, b) = (dot(100., 0.), dot(500., 200.));
        for (mark, on, beside) in [
            (Mark::Camera(a, b), dot(300., 105.), dot(300., 200.)),
            (
                Mark::Subject(vec![a, dot(300., 200.), b]),
                dot(400., 205.),
                dot(300., 60.),
            ),
            // Not in the middle of it.
            (Mark::Frame(b, a), dot(105., 100.), dot(300., 100.)),
            (Mark::Words(note), dot(120., 10.), dot(200., 0.)),
        ] {
            assert!(meant(&mark, on, 10., wide), "{mark:?}");
            assert!(!meant(&mark, beside, 10., wide), "{mark:?}");
            assert!(area(&mark, wide).has(on.x, on.y));
            let far = moved(&mark, (1000., -50.));
            let there = dot(on.x + 1000., on.y - 50.);
            assert!(meant(&far, there, 10., wide) && !meant(&far, on, 10., wide));
            let (was, is) = (area(&mark, wide), area(&far, wide));
            assert!((is.x - was.x - 1000.).abs() < 0.1 && (is.w - was.w).abs() < 0.1);
        }
    }

    #[test]
    fn a_frame_is_dashed_from_corner_to_corner() {
        let (a, b) = (
            Dot::default(),
            Dot {
                x: 200.,
                y: 100.,
                p: 0.,
            },
        );
        let mut corners = [(0., 0.), (200., 0.), (200., 100.), (0., 100.)].to_vec();
        for piece in pieces(&Mark::Frame(a, b)) {
            let Piece::Line(line, ..) = piece else {
                panic!("filled");
            };
            corners.retain(|c| !line.iter().any(|p| (p.0 - c.0).hypot(p.1 - c.1) < 0.01));
        }
        assert!(corners.is_empty());
    }
}

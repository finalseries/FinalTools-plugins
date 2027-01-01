//! What is seen of a picture in which a colour is looked for, dot by dot: no dot of the screen is between two of the picture when
//! it is large, and what is small is made of all it stands for. And the colours, as they are written.

use convert_core::Dots;
use image::{Rgba, RgbaImage};

/// One that is half as large as the one before, or the picture itself.
struct Level {
    size: (usize, usize),
    /// Red, green, blue and how much is seen. In all but the first that is in the colours already.
    dots: Vec<u8>,
}

pub struct Picture {
    levels: Vec<Level>,
}

/// What shines through: two colours, in squares.
pub type Ground = [u8; 2];

/// So many of the picture's dots are in the glass, each way.
pub const IN_GLASS: u32 = 11;

impl Picture {
    pub fn new(dots: Dots) -> Picture {
        let (wide, high) = dots.size;
        let mut levels = vec![Level {
            size: (wide as usize, high as usize),
            dots: dots.rgba,
        }];
        // Smaller than this it is never seen.
        while let Some(last) = levels.last().filter(|l| l.size.0.min(l.size.1) > 128) {
            let next = last.half(levels.len() == 1);
            levels.push(next);
        }
        Picture { levels }
    }

    pub fn size(&self) -> (u32, u32) {
        let (wide, high) = self.levels[0].size;
        (wide as u32, high as u32)
    }

    /// Its colour, and how much is seen of it.
    pub fn dot(&self, (x, y): (u32, u32)) -> [u8; 4] {
        self.levels[0].at(x as usize, y as usize)
    }

    /// A part of it, for a place on the screen of this size: `zoom` dots of the screen for one of the picture, with `middle` of the
    /// picture in the middle. Blue is first, as the window has it. Where there is no picture there is nothing.
    pub fn part(
        &self,
        size: (u32, u32),
        zoom: f64,
        middle: (f64, f64),
        ground: Ground,
    ) -> RgbaImage {
        let step = 1. / zoom;
        let level = step
            .log2()
            .floor()
            .clamp(0., (self.levels.len() - 1) as f64);
        let scale = level.exp2();
        let (from, is_first) = (&self.levels[level as usize], level == 0.);
        // Two of each, a quarter of the way to each side. One dot that is larger than the screen's has one colour.
        let apart = if step > 1. { 0.25 } else { 0. };
        let places = |room: u32, middle: f64, side: usize| -> Vec<Option<[usize; 2]>> {
            let all = self.side(side);
            let mut places: Vec<_> = (0..room)
                .map(|n| {
                    let at = middle + (f64::from(n) + 0.5 - f64::from(room) / 2.) * step;
                    let two = [-apart, apart].map(|part| {
                        let at = ((at + part * step) / scale).max(0.) as usize;
                        at.min([from.size.0, from.size.1][side] - 1)
                    });
                    (0. ..all).contains(&at).then_some(two)
                })
                .collect();
            // What is between the middles of two of the screen's is seen too.
            if all < step && places.iter().all(Option::is_none) {
                let at = f64::from(room) / 2. + (all / 2. - middle) / step;
                if let Some(place) = (at >= 0.).then(|| places.get_mut(at as usize)).flatten() {
                    *place = Some([0, [from.size.0, from.size.1][side] - 1]);
                }
            }
            places
        };
        let across = places(size.0, middle.0, 0);
        let down = places(size.1, middle.1, 1);
        let mut made = RgbaImage::new(size.0, size.1);
        let rows = made.chunks_exact_mut((size.0 as usize * 4).max(4));
        for (y, (row, down)) in rows.zip(&down).enumerate() {
            let Some(down) = down else { continue };
            for (x, (to, across)) in row
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(&across)
                .enumerate()
            {
                let Some(across) = across else { continue };
                let mut sum = [0u32; 4];
                for y in down {
                    for x in across {
                        let dot = from.at(*x, *y);
                        let dot = if is_first { soaked(dot) } else { dot };
                        sum.iter_mut()
                            .zip(dot)
                            .for_each(|(s, d)| *s += u32::from(d));
                    }
                }
                let is_odd = (x / 12 + y / 12) % 2 == 1;
                *to = over(sum.map(|s| (s + 2) / 4), ground[usize::from(is_odd)]);
            }
        }
        made
    }

    fn side(&self, side: usize) -> f64 {
        let (wide, high) = self.levels[0].size;
        [wide, high][side] as f64
    }

    /// The dots around one of them, in a square of this side. Beside the picture there is nothing.
    pub fn glass(&self, dot: (u32, u32), side: u32, ground: Ground) -> RgbaImage {
        let (wide, high) = self.size();
        let of = |n: u32, middle: u32, room: u32| {
            let at = i64::from(n * IN_GLASS / side) + i64::from(middle) - i64::from(IN_GLASS / 2);
            u32::try_from(at).ok().filter(|at| *at < room)
        };
        RgbaImage::from_fn(side, side, |x, y| {
            let (Some(from_x), Some(from_y)) = (of(x, dot.0, wide), of(y, dot.1, high)) else {
                return Rgba([24, 22, 22, 255]);
            };
            let is_odd = (x / 6 + y / 6) % 2 == 1;
            let dot = soaked(self.dot((from_x, from_y))).map(u32::from);
            Rgba(over(dot, ground[usize::from(is_odd)]))
        })
    }
}

impl Level {
    fn at(&self, x: usize, y: usize) -> [u8; 4] {
        let at = (y * self.size.0 + x) * 4;
        [0, 1, 2, 3].map(|n| self.dots[at + n])
    }

    fn half(&self, is_first: bool) -> Level {
        let size = (self.size.0 / 2, self.size.1 / 2);
        let mut dots = Vec::with_capacity(size.0 * size.1 * 4);
        for y in 0..size.1 {
            for x in 0..size.0 {
                let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(right, down)| {
                    let dot = self.at(x * 2 + right, y * 2 + down);
                    if is_first {
                        soaked(dot)
                    } else {
                        dot
                    }
                });
                let sum = |n: usize| four.iter().map(|d| u32::from(d[n])).sum::<u32>();
                dots.extend([0, 1, 2, 3].map(|n| ((sum(n) + 2) / 4) as u8));
            }
        }
        Level { size, dots }
    }
}

/// With how much is seen of it in its colours.
fn soaked([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    if a == 255 {
        return [r, g, b, a];
    }
    let part = |c: u8| ((u32::from(c) * u32::from(a) + 127) / 255) as u8;
    [part(r), part(g), part(b), a]
}

/// On a grey, with blue first.
fn over([r, g, b, a]: [u32; 4], ground: u8) -> [u8; 4] {
    let under = (u32::from(ground) * (255 - a) + 127) / 255;
    let on = |c: u32| (c + under).min(255) as u8;
    [on(b), on(g), on(r), 255]
}

/// The middle of it as a square that is no larger than this, with blue first.
pub fn square(dots: &Dots, side: u32) -> RgbaImage {
    let (wide, high) = dots.size;
    let short = wide.min(high);
    let all = RgbaImage::from_raw(wide, high, dots.rgba.clone()).unwrap_or_default();
    let (left, top) = ((wide - short) / 2, (high - short) / 2);
    let middle = image::imageops::crop_imm(&all, left, top, short, short).to_image();
    let mut made = match short > side {
        true => image::imageops::thumbnail(&middle, side, side),
        false => middle,
    };
    made.pixels_mut().for_each(|p| p.0.swap(0, 2));
    made
}

pub type Colour = [u8; 3];

pub fn hex([r, g, b]: Colour) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

pub fn rgb([r, g, b]: Colour) -> String {
    format!("{r}, {g}, {b}")
}

pub fn hsl(colour: Colour) -> String {
    let [r, g, b] = colour.map(|c| f64::from(c) / 255.);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let (light, width) = ((most + least) / 2., most - least);
    if width == 0. {
        return format!("0, 0%, {:.0}%", light * 100.);
    }
    let full = width / (1. - (2. * light - 1.).abs());
    let turn = if most == r {
        ((g - b) / width).rem_euclid(6.)
    } else if most == g {
        (b - r) / width + 2.
    } else {
        (r - g) / width + 4.
    };
    let turn = (turn * 60.).round() % 360.;
    format!("{turn:.0}, {:.0}%, {:.0}%", full * 100., light * 100.)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: Ground = [255; 2];

    /// Each dot says where it is.
    fn places(wide: u32, high: u32) -> Picture {
        let dots = (0..high).flat_map(|y| (0..wide).flat_map(move |x| [x as u8, y as u8, 9, 255]));
        Picture::new(Dots {
            size: (wide, high),
            rgba: dots.collect(),
        })
    }

    #[test]
    fn colours_are_written_as_everywhere() {
        for (colour, says) in [
            ([0, 0, 0], ("#000000", "0, 0%, 0%")),
            ([255, 255, 255], ("#FFFFFF", "0, 0%, 100%")),
            ([255, 0, 0], ("#FF0000", "0, 100%, 50%")),
            ([0, 113, 227], ("#0071E3", "210, 100%, 45%")),
            ([255, 0, 1], ("#FF0001", "0, 100%, 50%")),
            ([191, 64, 128], ("#BF4080", "330, 50%, 50%")),
            ([32, 178, 170], ("#20B2AA", "177, 70%, 41%")),
        ] {
            assert_eq!((hex(colour).as_str(), hsl(colour).as_str()), says);
        }
        assert_eq!(rgb([1, 20, 255]), "1, 20, 255");
    }

    #[test]
    fn a_large_dot_has_its_own_colour_up_to_its_edge() {
        let made = places(9, 7).part((40, 40), 4., (4.5, 3.5), WHITE);
        // The picture is 36 wide and 28 high, in the middle.
        assert_eq!(made.get_pixel(1, 20).0, [0; 4]);
        assert_eq!(made.get_pixel(20, 5).0, [0; 4]);
        for (x, y, is) in [
            (2, 6, [0, 0]),
            (5, 6, [0, 0]),
            (6, 9, [1, 0]),
            (37, 33, [8, 6]),
        ] {
            assert_eq!(made.get_pixel(x, y).0, [9, is[1], is[0], 255], "{x} {y}");
        }
    }

    #[test]
    fn one_that_is_small_is_the_same_picture() {
        let picture = places(256, 256);
        let made = picture.part((32, 32), 0.125, (128., 128.), WHITE);
        for (x, y) in [(0, 0), (16, 8), (31, 31)] {
            let [_, g, r, _] = made.get_pixel(x, y).0;
            let is = |c: u8, at: u32| u32::from(c).abs_diff(at * 8 + 4) <= 2;
            assert!(is(r, x) && is(g, y), "{x} {y}: {r} {g}");
        }
    }

    #[test]
    fn no_dot_of_the_screen_is_between_two_large_ones() {
        let rgba = [[255, 0, 0, 255], [0, 0, 255, 255]].concat();
        let picture = Picture::new(Dots { size: (2, 1), rgba });
        for zoom in [1., 1.5, 48.] {
            let made = picture.part((761, 49), zoom, (1., 0.5), WHITE);
            let is_own = |p: &Rgba<u8>| matches!(p.0, [0, 0, 255, _] | [255, 0, 0, _] | [.., 0]);
            assert!(made.pixels().all(is_own), "{zoom}");
        }
    }

    #[test]
    fn a_line_is_seen_however_thin_it_is() {
        let line = |size| {
            Picture::new(Dots {
                size,
                rgba: [9, 8, 7, 255].repeat(2000),
            })
        };
        let seen = |made: RgbaImage| made.pixels().filter(|p| p.0 == [7, 8, 9, 255]).count();
        for room in [(760, 494), (761, 495)] {
            let made = line((2000, 1)).part(room, 0.38, (1000., 0.5), WHITE);
            assert!(seen(made).abs_diff(760) <= 1);
            let made = line((1, 2000)).part((room.1, room.0), 0.38, (0.5, 1000.), WHITE);
            assert!(seen(made).abs_diff(760) <= 1);
        }
    }

    #[test]
    fn what_cannot_be_seen_gives_no_colour_to_what_is_beside_it() {
        let rgba = [[255, 0, 0, 255], [0, 255, 0, 0]].concat();
        let picture = Picture::new(Dots { size: (2, 1), rgba });
        let made = picture.part((1, 1), 0.5, (1., 0.5), WHITE);
        assert_eq!(made.get_pixel(0, 0).0, [127, 127, 255, 255]);
        assert_eq!(picture.dot((1, 0)), [0, 255, 0, 0]);
    }

    #[test]
    fn the_glass_has_the_dot_in_its_middle_and_nothing_beside_the_picture() {
        let picture = places(20, 20);
        let made = picture.glass((5, 7), 110, WHITE);
        assert_eq!(made.get_pixel(50, 50).0, [9, 7, 5, 255]);
        assert_eq!(made.get_pixel(59, 59).0, [9, 7, 5, 255]);
        assert_eq!(made.get_pixel(60, 50).0, [9, 7, 6, 255]);
        let corner = picture.glass((0, 0), 110, WHITE);
        assert_eq!(corner.get_pixel(0, 0), corner.get_pixel(49, 90));
        assert_eq!(corner.get_pixel(50, 50).0, [9, 0, 0, 255]);
    }

    #[test]
    fn of_a_wide_picture_the_middle_is_shown() {
        let rgba = (0..300u32)
            .flat_map(|n| [(n % 30) as u8 * 8, 0, 1, 255])
            .collect();
        let dots = Dots {
            size: (30, 10),
            rgba,
        };
        let made = square(&dots, 40);
        assert_eq!(made.dimensions(), (10, 10));
        assert_eq!(made.get_pixel(0, 0).0, [1, 0, 80, 255]);
        assert_eq!(square(&dots, 5).dimensions(), (5, 5));
    }
}

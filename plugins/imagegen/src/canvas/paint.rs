//! A part of a picture that is painted over, so that only that is changed. A service takes the paint as a hint, or not quite to
//! the pixel; so whatever comes back, all outside it is put back as it was.

use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::{DynamicImage, GrayImage, ImageFormat, Luma, Rgb, RgbImage, RgbaImage};
use serde::{Deserialize, Serialize};

use super::book;
use crate::api::{Format, Lane};

/// One stroke of the brush. All in widths of the picture, so that it fits whatever size that is seen in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    /// Half of how wide it is.
    pub r: f32,
    pub points: Vec<(f32, f32)>,
}

/// What is painted over on one picture.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Paint {
    /// The picture's name among the copies: on another one it means nothing.
    pub of: String,
    pub strokes: Vec<Stroke>,
}

impl Paint {
    /// What no file should hold goes.
    pub fn mend(&mut self) {
        let fits = |v: f32| v.is_finite() && (-1. ..=20.).contains(&v);
        self.strokes.retain_mut(|s| {
            s.points.retain(|p| fits(p.0) && fits(p.1));
            s.r.is_finite() && s.r > 0. && s.r <= 1. && !s.points.is_empty()
        });
    }

    /// All of it as bytes, to be told from another one by.
    pub fn bytes(&self) -> impl Iterator<Item = u8> + '_ {
        let strokes = self.strokes.iter().flat_map(|s| {
            let points = s.points.iter().flat_map(|p| [p.0, p.1]);
            [s.r].into_iter().chain(points)
        });
        strokes.flat_map(f32::to_le_bytes)
    }
}

/// The longer side the strokes are drawn at. Finer than a hand is.
const FINE: u32 = 1024;
/// The longest side a picture is sent and asked for with. More costs more, and what is outside the paint is never of it.
const SENT: u32 = 2048;
/// Google takes no smaller side than this.
const LEAST: u32 = 512;
/// What covers the paint where a service is shown it. The prompt names it.
const MAGENTA: [u8; 3] = [255, 0, 255];
/// OpenAI's limits for a picture's size: in steps, in all, and how long to how wide.
const STEP: u32 = 16;
const LEAST_PIXELS: f32 = 655_360.;
const LONGEST: f32 = 3.;

/// The strokes on a picture of this size: white where there is paint.
fn area(strokes: &[Stroke], (w, h): (u32, u32)) -> GrayImage {
    let scale = (FINE as f32 / w.max(h) as f32).min(1.);
    let of = |side: u32| ((side as f32 * scale).round() as u32).max(1);
    let mut area = GrayImage::new(of(w), of(h));
    for stroke in strokes {
        draw(&mut area, stroke, 0);
    }
    area
}

/// A stroke from its point `from` on.
pub fn draw(area: &mut GrayImage, stroke: &Stroke, from: usize) {
    let (w, h) = area.dimensions();
    let wide = w as f32;
    let r = (stroke.r * wide).max(1.);
    let at = |i: usize| (stroke.points[i].0 * wide, stroke.points[i].1 * wide);
    for i in from..stroke.points.len() {
        let (from, to) = (at(i.saturating_sub(1)), at(i));
        let span = |a: f32, b: f32, side: u32| {
            let low = (a.min(b) - r).floor().clamp(0., side as f32) as u32;
            let high = (a.max(b) + r).ceil().clamp(0., side as f32) as u32;
            low..high
        };
        for y in span(from.1, to.1, h) {
            for x in span(from.0, to.0, w) {
                if apart((x as f32 + 0.5, y as f32 + 0.5), from, to) <= r {
                    area.put_pixel(x, y, Luma([255]));
                }
            }
        }
    }
}

/// How far a point is from a line.
fn apart(p: (f32, f32), from: (f32, f32), to: (f32, f32)) -> f32 {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let long = dx * dx + dy * dy;
    let along = if long > 0. {
        (((p.0 - from.0) * dx + (p.1 - from.1) * dy) / long).clamp(0., 1.)
    } else {
        0.
    };
    (p.0 - from.0 - along * dx).hypot(p.1 - from.1 - along * dy)
}

/// A picture with paint on it.
pub struct Painted {
    picture: RgbaImage,
    area: GrayImage,
}

/// What a service gets of it.
pub struct Sent {
    pub picture: Vec<u8>,
    /// As large as the picture. OpenAI wants the paint to be clear, and Google wants it white on black. The subscription has no
    /// place for either, and gets the picture with the paint on it.
    pub mask: (Format, Vec<u8>),
    /// The size to ask OpenAI for, if it draws one of this shape.
    pub size: Option<String>,
}

impl Painted {
    pub fn new(picture: &[u8], strokes: &[Stroke]) -> Option<Painted> {
        let picture = book::upright(picture)?.into_rgba8();
        let area = area(strokes, picture.dimensions());
        let any = area.pixels().any(|p| p.0[0] > 0);
        any.then_some(Painted { picture, area })
    }

    /// None for a picture too narrow for the service.
    pub fn send(&self, lane: Lane) -> Option<Sent> {
        let (w, h) = self.picture.dimensions();
        let (long, short) = (w.max(h) as f32, w.min(h) as f32);
        let mut scale = (SENT as f32 / long).min(1.);
        if lane == Lane::Gemini && short * scale < LEAST as f32 {
            scale = LEAST as f32 / short;
            // A narrow strip would become a huge picture.
            if long * scale > 2. * SENT as f32 {
                return None;
            }
        }
        let of = |side: u32| ((side as f32 * scale).round() as u32).max(1);
        let size = (of(w), of(h));
        let picture = if size == (w, h) {
            self.picture.clone()
        } else {
            imageops::resize(&self.picture, size.0, size.1, FilterType::CatmullRom)
        };
        let area = imageops::resize(&self.area, size.0, size.1, FilterType::Triangle);
        let there = |x, y| area.get_pixel(x, y).0[0] > 127;
        let mask = match lane {
            Lane::Gemini => {
                let mask = GrayImage::from_fn(size.0, size.1, |x, y| {
                    Luma([if there(x, y) { 255 } else { 0 }])
                });
                (Format::Png, write(&DynamicImage::ImageLuma8(mask))?)
            }
            Lane::Key => {
                let mask = RgbaImage::from_fn(size.0, size.1, |x, y| {
                    image::Rgba([0, 0, 0, if there(x, y) { 0 } else { 255 }])
                });
                (Format::Png, write(&DynamicImage::ImageRgba8(mask))?)
            }
            Lane::Account => {
                // What is clear would be black in a JPEG.
                let covered = RgbImage::from_fn(size.0, size.1, |x, y| {
                    let [r, g, b, a] = picture.get_pixel(x, y).0;
                    let on_white = |c: u8| 255 - ((255 - u32::from(c)) * u32::from(a) / 255) as u8;
                    Rgb(if there(x, y) {
                        MAGENTA
                    } else {
                        [r, g, b].map(on_white)
                    })
                });
                let mut out = Vec::new();
                let to = JpegEncoder::new_with_quality(&mut out, 90);
                covered.write_with_encoder(to).ok()?;
                (Format::Jpeg, out)
            }
        };
        Some(Sent {
            picture: png(picture)?,
            mask,
            size: asked(size),
        })
    }

    /// The answer where the paint is, and the picture as it was everywhere else. None when the answer has another shape: the two do
    /// not lie on each other then.
    pub fn keep(self, answer: &[u8]) -> Option<Vec<u8>> {
        let answer = book::upright(answer)?.into_rgba8();
        let (w, h) = self.picture.dimensions();
        let shape = |w: u32, h: u32| w as f32 / h as f32;
        let ratio = shape(answer.width(), answer.height()) / shape(w, h);
        if !(0.96..1.04).contains(&ratio) {
            return None;
        }
        let answer = if answer.dimensions() == (w, h) {
            answer
        } else {
            imageops::resize(&answer, w, h, FilterType::CatmullRom)
        };
        // Soft towards the inside, so that nothing outside is touched.
        let soft = imageops::blur(
            &self.area,
            self.area.width().max(self.area.height()) as f32 / 340.,
        );
        let soft = imageops::resize(&soft, w, h, FilterType::Triangle);
        let mut picture = self.picture;
        for ((to, from), area) in picture.pixels_mut().zip(answer.pixels()).zip(soft.pixels()) {
            let much = (u32::from(area.0[0]) * 2).saturating_sub(255);
            for (to, from) in to.0.iter_mut().zip(from.0) {
                let sum = u32::from(from) * much + u32::from(*to) * (255 - much);
                *to = ((sum + 127) / 255) as u8;
            }
        }
        png(picture)
    }
}

/// The nearest size OpenAI draws.
fn asked((w, h): (u32, u32)) -> Option<String> {
    let (w, h) = (w as f32, h as f32);
    if w.max(h) / w.min(h) > LONGEST - 0.1 {
        return None;
    }
    let grow = (LEAST_PIXELS / (w * h)).sqrt().max(1.);
    // A little small would be refused, so it is rounded up when it has to grow.
    let of = |side: f32| {
        let steps = side * grow / STEP as f32;
        STEP * if grow > 1. {
            steps.ceil()
        } else {
            steps.round()
        } as u32
    };
    Some(format!("{}x{}", of(w), of(h)))
}

/// Without a layer for what is clear when nothing is: that makes a third more.
fn png(picture: RgbaImage) -> Option<Vec<u8>> {
    let clear = picture.pixels().any(|p| p.0[3] < 255);
    let picture = DynamicImage::ImageRgba8(picture);
    if clear {
        write(&picture)
    } else {
        write(&DynamicImage::ImageRgb8(picture.into_rgb8()))
    }
}

fn write(picture: &DynamicImage) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let to = &mut Cursor::new(&mut out);
    picture.write_to(to, ImageFormat::Png).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::book::tests::png as flat;

    /// Across the upper half from the left to the middle.
    fn stroke() -> Vec<Stroke> {
        vec![Stroke {
            r: 0.1,
            points: vec![(0.2, 0.2), (0.5, 0.2)],
        }]
    }

    fn stroke_at(y: f32) -> Vec<Stroke> {
        vec![Stroke {
            r: 0.1,
            points: vec![(0.2, y)],
        }]
    }

    fn open(bytes: &[u8]) -> RgbaImage {
        image::load_from_memory(bytes).unwrap().into_rgba8()
    }

    #[test]
    fn only_what_is_painted_is_changed() {
        let before = flat(400, 200, [10, 20, 30]);
        let painted = Painted::new(&before, &stroke()).unwrap();
        // The answer is of another size, as they are.
        let after = open(&painted.keep(&flat(816, 400, [250, 0, 0])).unwrap());
        assert_eq!(after.dimensions(), (400, 200));
        let at = |x, y| after.get_pixel(x, y).0;
        assert_eq!(at(140, 80), [250, 0, 0, 255], "in the middle of the paint");
        for (x, y) in [(5, 5), (140, 125), (300, 80), (399, 199)] {
            assert_eq!(at(x, y), [10, 20, 30, 255], "{x} {y}");
        }
        let changed = after.pixels().filter(|p| p.0 != [10, 20, 30, 255]).count();
        let all = area(&stroke(), (400, 200));
        let all = all.pixels().filter(|p| p.0[0] > 0).count();
        assert!(
            changed <= all && changed * 10 > all * 9,
            "{changed} of {all}"
        );
    }

    #[test]
    fn a_picture_of_another_shape_is_not_laid_over_it() {
        let painted = Painted::new(&flat(400, 200, [0; 3]), &stroke()).unwrap();
        assert_eq!(painted.keep(&flat(300, 300, [9; 3])), None);
        let far = [Stroke {
            r: 0.1,
            points: vec![(3., 3.)],
        }];
        assert!(
            Painted::new(&flat(40, 20, [0; 3]), &far).is_none(),
            "beside it"
        );
        assert!(Painted::new(b"nothing", &stroke()).is_none());
    }

    #[test]
    fn each_service_gets_the_mask_it_wants() {
        let painted = Painted::new(&flat(400, 200, [7; 3]), &stroke()).unwrap();
        let sent = painted.send(Lane::Key).unwrap();
        let (picture, mask) = (open(&sent.picture), open(&sent.mask.1));
        assert_eq!(
            (picture.dimensions(), mask.dimensions()),
            ((400, 200), (400, 200))
        );
        assert_eq!(mask.get_pixel(140, 80).0[3], 0);
        assert_eq!(mask.get_pixel(300, 80).0[3], 255);
        assert_eq!(sent.size.unwrap(), "1152x576");
        let sent = painted.send(Lane::Account).unwrap();
        let (picture, covered) = (open(&sent.picture), open(&sent.mask.1));
        assert_eq!(sent.mask.0, Format::Jpeg);
        assert_eq!(picture.get_pixel(140, 80).0, [7, 7, 7, 255]);
        assert_eq!(covered.dimensions(), (400, 200));
        let near = |x, y, c: [u8; 3]| {
            let is = covered.get_pixel(x, y).0;
            assert!((0..3).all(|i| is[i].abs_diff(c[i]) < 6), "{is:?}");
        };
        near(140, 80, MAGENTA);
        near(300, 80, [7; 3]);
        let sent = painted.send(Lane::Gemini).unwrap();
        let (picture, mask) = (open(&sent.picture), open(&sent.mask.1));
        assert_eq!(
            (picture.dimensions(), mask.dimensions()),
            ((1024, 512), (1024, 512))
        );
        assert_eq!(mask.get_pixel(358, 205).0, [255; 4]);
        assert_eq!(mask.get_pixel(800, 205).0, [0, 0, 0, 255]);
    }

    #[test]
    fn a_strip_does_not_become_a_huge_picture() {
        let strip = |w| Painted::new(&flat(w, 4, [7; 3]), &stroke_at(0.001)).unwrap();
        assert!(strip(2000).send(Lane::Gemini).is_none());
        assert!(strip(2000).send(Lane::Key).is_some());
        let sent = strip(32).send(Lane::Gemini).unwrap();
        assert_eq!(open(&sent.picture).dimensions(), (4096, 512));
    }

    #[test]
    fn the_size_asked_for_is_one_openai_draws() {
        for size in [
            (1024, 1024),
            (2048, 1152),
            (300, 200),
            (1000, 1500),
            (2048, 768),
        ] {
            let asked = asked(size).unwrap();
            let (w, h) = asked.split_once('x').unwrap();
            let (w, h): (u32, u32) = (w.parse().unwrap(), h.parse().unwrap());
            assert!(w % STEP == 0 && h % STEP == 0, "{asked}");
            assert!(w * h >= 655_360 && w.max(h) <= 3 * w.min(h), "{asked}");
            let ratio = (w as f32 / h as f32) / (size.0 as f32 / size.1 as f32);
            assert!((0.97..1.03).contains(&ratio), "{asked} for {size:?}");
        }
        assert_eq!(asked((2048, 1152)).unwrap(), "2048x1152");
        assert_eq!(asked((2000, 400)), None);
    }

    #[test]
    fn damaged_paint_is_mended() {
        let mut paint = Paint {
            of: "a".into(),
            strokes: stroke(),
        };
        let first: Vec<u8> = paint.bytes().collect();
        paint.strokes[0].points.push((f32::NAN, 0.));
        paint.strokes.push(Stroke::default());
        assert_ne!(first, paint.bytes().collect::<Vec<u8>>());
        paint.mend();
        assert_eq!(paint.strokes, stroke());
    }
}

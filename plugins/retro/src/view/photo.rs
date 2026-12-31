//! The handhelds as they were sold, drawn by mezzb for libretro: see `shells/README.md`.

use std::sync::{Arc, OnceLock};

use gpui::prelude::*;
use gpui::{
    canvas, point, px, rgb, size, Bounds, Corners, Div, Hsla, PathBuilder, Pixels, Point,
    RenderImage, Window,
};
use image::imageops::{crop_imm, thumbnail};
use image::{Frame, ImageFormat, RgbaImage};
use mgba_core::button;

use super::shell::{filled, Spot};
use super::stage::layer;

/// All measures are of a picture this large. The files are larger.
const WIDE: f32 = 1536.;
const HIGH: f32 = 864.;
/// How high the smaller one is, for where a handheld is shown to be chosen.
const SMALL: u32 = 170;

/// Something that lights up.
enum Light {
    /// Its middle, and how far it reaches from there.
    Disc(f32, f32, f32),
    /// Left, top, how wide and how high.
    Bar(f32, f32, f32, f32),
    Shape(&'static [(f32, f32)]),
}

/// One of the two.
struct Kind {
    file: &'static [u8],
    /// What of it is ever seen: left, top, how wide and how high.
    seen: (f32, f32, f32, f32),
    /// The middle of the game on it, and how high that is.
    game: (f32, f32, f32),
    /// How much of the panel's height the game has. None: all of the picture is to be seen.
    part: Option<f32>,
    /// The colour at its edges, for a panel of another shape.
    edge: u32,
    lights: &'static [(u16, Light)],
}

/// The game is as large as the dark glass around the screen lets it be, and so low that its corners are on the glass.
static GBA: Kind = Kind {
    file: include_bytes!("shells/gba.png"),
    seen: (0., 0., WIDE, HIGH),
    game: (768., 441., 552.),
    part: None,
    edge: 0x4a6e69,
    lights: &[
        (button::UP, Light::Bar(102., 292., 70., 74.)),
        (button::DOWN, Light::Bar(102., 436., 70., 74.)),
        (button::LEFT, Light::Bar(28., 366., 74., 70.)),
        (button::RIGHT, Light::Bar(172., 366., 74., 70.)),
        (button::A, Light::Disc(1474., 374.5, 51.)),
        (button::B, Light::Disc(1319., 424.5, 51.)),
        (button::START, Light::Disc(252.5, 640.5, 24.)),
        (button::SELECT, Light::Disc(252.5, 736.5, 24.)),
        (button::L, Light::Shape(LEFT)),
        (button::R, Light::Shape(RIGHT)),
    ],
};

const LEFT: &[(f32, f32)] = &[
    (0., 92.),
    (28., 72.),
    (62., 59.),
    (110., 52.),
    (243., 40.),
    (190., 66.),
    (150., 84.),
    (108., 96.),
    (40., 104.),
    (0., 116.),
];
const RIGHT: &[(f32, f32)] = &[
    (1536., 92.),
    (1508., 72.),
    (1474., 59.),
    (1426., 52.),
    (1293., 40.),
    (1346., 66.),
    (1386., 84.),
    (1428., 96.),
    (1496., 104.),
    (1536., 116.),
];

/// Its keys are below what is seen of it.
static GB: Kind = Kind {
    file: include_bytes!("shells/gb.png"),
    seen: (240., 136., 1056., 592.),
    game: (768., 432., 460.8),
    part: Some(0.84),
    edge: 0x36413f,
    lights: &[],
};

impl Kind {
    /// As the window wants it, and a small one.
    fn read(&self) -> Option<[RgbaImage; 2]> {
        let all = image::load_from_memory_with_format(self.file, ImageFormat::Png).ok()?;
        let all = all.to_rgba8();
        let times = all.width() as f32 / WIDE;
        let (x, y, wide, high) = self.seen;
        let [x, y, wide, high] = [x, y, wide, high].map(|v| (v * times).round() as u32);
        let mut seen = crop_imm(&all, x, y, wide, high).to_image();
        for point in seen.pixels_mut() {
            let [r, g, b, a] = point.0;
            // The hole is behind the game.
            let on = |c: u8| (u16::from(c) * u16::from(a) / 255) as u8;
            point.0 = [on(b), on(g), on(r), 255];
        }
        let small = thumbnail(&seen, (wide * SMALL).div_ceil(high), SMALL);
        let large = match high > 1600 {
            true => thumbnail(&seen, wide / 2, high / 2),
            false => seen,
        };
        Some([large, small])
    }
}

/// Large and small.
type Two = [Arc<RenderImage>; 2];

/// What was read of both, the wide one first.
#[derive(Clone, Default)]
pub struct Photos(Arc<OnceLock<[Option<Two>; 2]>>);

impl Photos {
    pub fn are_read(&self) -> bool {
        self.0.get().is_some()
    }

    /// Takes a moment, and is not for the thread of the window.
    pub fn read(&self) {
        let ready = |image| Arc::new(RenderImage::new(vec![Frame::new(image)]));
        self.0
            .get_or_init(|| [&GBA, &GB].map(|kind| kind.read().map(|two| two.map(ready))));
    }

    pub fn of(&self, panel: (f32, f32), wide: bool) -> Photo {
        let (at, kind) = if wide { (0, &GBA) } else { (1, &GB) };
        let large = match kind.part {
            Some(part) => part * panel.1 / kind.game.2,
            None => (panel.0 / WIDE).max(panel.1 / HIGH),
        };
        let from = match kind.part {
            Some(_) => (kind.game.0, kind.game.1),
            None => (WIDE / 2., HIGH / 2.),
        };
        Photo {
            kind,
            images: self.0.get().and_then(|all| all[at].clone()),
            large,
            from: point(panel.0 / 2. - from.0 * large, panel.1 / 2. - from.1 * large),
        }
    }
}

/// One of them, laid out for a panel.
pub struct Photo {
    kind: &'static Kind,
    images: Option<Two>,
    large: f32,
    /// Where its corner is.
    from: Point<f32>,
}

impl Photo {
    pub fn spot(&self) -> Spot {
        let (x, y, high) = self.kind.game;
        Spot {
            x: self.from.x + x * self.large,
            y: self.from.y + y * self.large,
            high: high * self.large,
        }
    }

    pub fn paint(self, held: u16, corners: Corners<Pixels>) -> Div {
        let picture = canvas(
            |_, _, _| {},
            move |whole, (), window, _| {
                filled(whole, corners, rgb(self.kind.edge), window);
                let from = whole.origin;
                let at = |x: f32, y: f32| {
                    from + point(
                        px(self.from.x + x * self.large),
                        px(self.from.y + y * self.large),
                    )
                };
                let (x, y, wide, high) = self.kind.seen;
                let bounds =
                    Bounds::new(at(x, y), size(px(wide * self.large), px(high * self.large)));
                let small = f32::from(bounds.size.height) * window.scale_factor() <= SMALL as f32;
                if let Some(images) = self.images {
                    let image = images[usize::from(small)].clone();
                    let _ = window.paint_image(whole, bounds, corners, image, 0, false);
                }
                let lit: Hsla = rgb(0xff6a3d).into();
                for (key, light) in self.kind.lights {
                    if held & key != 0 {
                        light.paint(at, self.large, lit.opacity(0.62), window);
                    }
                }
            },
        );
        layer().child(picture.size_full())
    }
}

impl Light {
    fn paint(
        &self,
        at: impl Fn(f32, f32) -> Point<Pixels>,
        large: f32,
        color: Hsla,
        window: &mut Window,
    ) {
        let bar = |x, y, wide: f32, high: f32, round: f32, window: &mut Window| {
            let bounds = Bounds::new(at(x, y), size(px(wide * large), px(high * large)));
            filled(bounds, Corners::all(px(round * large)), color, window);
        };
        match *self {
            Light::Disc(x, y, far) => bar(x - far, y - far, far * 2., far * 2., far, window),
            Light::Bar(x, y, wide, high) => bar(x, y, wide, high, 6., window),
            Light::Shape(points) => {
                let mut shape = PathBuilder::fill();
                let points: Vec<_> = points.iter().map(|(x, y)| at(*x, *y)).collect();
                shape.add_polygon(&points, true);
                if let Ok(shape) = shape.build() {
                    window.paint_path(shape, color);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_are_read_and_the_game_covers_their_screens() {
        // Where the holes in the files are, in points of these.
        for (kind, hole) in [
            (&GBA, [960., 440., 2880., 1720.]),
            (&GB, [1290., 514., 2550., 1646.]),
        ] {
            let [large, small] = kind.read().unwrap();
            assert_eq!(small.height(), SMALL);
            assert!(large.height() > 1000);
            let ratio = if kind.part.is_none() {
                1.5
            } else {
                160. / 144.
            };
            let (x, y, high) = kind.game;
            let wide = high * ratio;
            let [left, top, right, bottom] = hole.map(|v: f32| v / 2.5);
            assert!(x - wide / 2. <= left && x + wide / 2. >= right);
            assert!(y - high / 2. <= top && y + high / 2. >= bottom);
        }
    }

    #[test]
    fn a_panel_is_filled() {
        for wide in [true, false] {
            let photo = Photos::default().of((980., 552.), wide);
            let (x, y, w, h) = photo.kind.seen;
            assert!(photo.from.x + x * photo.large <= 0.01);
            assert!(photo.from.y + y * photo.large <= 0.01);
            assert!(photo.from.x + (x + w) * photo.large >= 979.99);
            assert!(photo.from.y + (y + h) * photo.large >= 551.99);
            let spot = photo.spot();
            assert!(spot.high > 552. * 0.63 && spot.y + spot.high / 2. < 552.);
        }
    }
}

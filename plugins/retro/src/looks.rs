//! What the panel can show, as pictures to choose from in the settings. Both are the person's own: the wall with the covers of their
//! games, and ES-DE with the theme they chose in it. What is missing of that is painted here.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use image::codecs::png::PngEncoder;
use image::imageops::{crop_imm, resize, thumbnail, FilterType};
use image::{ExtendedColorType, ImageEncoder, Rgba, RgbaImage};

use crate::kept::{mark, Face, Folder};
use crate::picture::{dusk, open, Picture};
use crate::wall::{At, Look, Wall, ENDLESS};

/// How large each is: shaped as the panel, and sharp where FinalTools shows it.
const WIDE: u32 = 640;
const HIGH: u32 = 360;
/// The panel, and how large a point of it is in the picture.
const PANEL: (f32, f32) = (980., 551.25);
const SMALLER: f32 = WIDE as f32 / PANEL.0;
const ROUND: f32 = 13.;
/// The wall is seen from a little further away than in the panel, for there is less room.
const ZOOM: f32 = 0.82;
/// How many of the games are on it.
const MANY: usize = 24;

/// Each as a PNG.
/// The same are those that were made at once.
#[derive(Clone, Debug)]
pub struct Looks {
    /// On light and on dark ground.
    pub wall: [Arc<Vec<u8>>; 2],
    pub es_de: Arc<Vec<u8>>,
}

/// What was made last, and the files it was made of. It is given again for as long as they are the same.
type Last<T> = Mutex<Option<(Vec<Option<String>>, T)>>;

fn once<T: Clone>(last: &Last<T>, files: &[PathBuf], make: impl FnOnce() -> T) -> T {
    let of: Vec<_> = files.iter().map(|f| mark(f)).collect();
    let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
    match last.as_ref().filter(|(was, _)| *was == of) {
        Some((_, made)) => made.clone(),
        None => last.insert((of, make())).1.clone(),
    }
}

impl PartialEq for Looks {
    fn eq(&self, other: &Looks) -> bool {
        let same = |a: &Arc<Vec<u8>>, b: &Arc<Vec<u8>>| Arc::ptr_eq(a, b);
        same(&self.wall[0], &other.wall[0]) && same(&self.es_de, &other.es_de)
    }
}

impl Looks {
    /// As large as the others, for as long as those are made.
    pub fn blank() -> Looks {
        static BLANK: OnceLock<Looks> = OnceLock::new();
        let blank = |colours: &Colours| Arc::new(framed(empty(colours.ground), colours));
        let make = || Looks {
            wall: [&LIGHT, &DARK].map(blank),
            es_de: blank(&DARK),
        };
        BLANK.get_or_init(make).clone()
    }

    /// With the covers of these games. `theme`: a picture of ES-DE as it looks there.
    pub fn of(folder: &Folder, games: BTreeSet<String>, theme: Option<PathBuf>) -> Looks {
        static WALL: Last<[Arc<Vec<u8>>; 2]> = Mutex::new(None);
        static ES_DE: Last<Arc<Vec<u8>>> = Mutex::new(None);
        let games = folder.covers(games, MANY);
        let file = |id: &String| folder.face_file(id, Face::Cover);
        let files: Vec<_> = games.iter().map(file).collect();
        let wall = once(&WALL, &files, || {
            let covers = games.iter().filter_map(|id| folder.face(id, Face::Cover));
            wall(&enough(covers.collect())).map(Arc::new)
        });
        let theme = theme.as_slice();
        let es_de = once(&ES_DE, theme, || {
            let theme = theme.first().and_then(|file| photo(file));
            Arc::new(framed(theme.unwrap_or_else(carousel), &DARK))
        });
        Looks { wall, es_de }
    }
}

type Colour = [u8; 3];

struct Colours {
    ground: Colour,
    ink: Colour,
}

const LIGHT: Colours = Colours {
    ground: [0xf5, 0xf5, 0xf7],
    ink: [0x1d, 0x1d, 0x1f],
};
const DARK: Colours = Colours {
    ground: [0x17, 0x17, 0x1a],
    ink: [0xf5, 0xf5, 0xf7],
};

/// As many as a wall without an end has. Whoever has next to none sees painted ones among theirs.
fn enough(mut covers: Vec<Picture>) -> Vec<Picture> {
    const PARTS: [[usize; 3]; 6] = [
        [0, 1, 2],
        [2, 1, 0],
        [1, 0, 2],
        [0, 2, 1],
        [1, 2, 0],
        [2, 0, 1],
    ];
    if covers.len() < PARTS.len() {
        let town = dusk();
        covers.extend(PARTS.iter().map(|from| {
            let point = |x: usize, y: usize| {
                let point = town.points[y * town.width + x].to_le_bytes();
                u32::from_le_bytes([point[from[0]], point[from[1]], point[from[2]], 0])
            };
            Picture::new(town.width, town.height, point)
        }));
    }
    let own = covers.len();
    for n in own..ENDLESS {
        covers.push(covers[n % own].clone());
    }
    covers
}

fn drawn(picture: &Picture) -> RgbaImage {
    RgbaImage::from_fn(picture.width as u32, picture.height as u32, |x, y| {
        let point = picture.points[y as usize * picture.width + x as usize];
        let [r, g, b, _] = point.to_le_bytes();
        Rgba([r, g, b, 255])
    })
}

/// Left, top, how wide and how high.
#[derive(Clone, Copy)]
struct Place(f32, f32, f32, f32);

impl Place {
    /// How far the middle of a point is outside of it. Less than 0 is inside.
    fn beyond(&self, round: f32, x: u32, y: u32) -> f32 {
        let Place(left, top, wide, high) = *self;
        let round = round.min(wide / 2.).min(high / 2.);
        let x = (x as f32 + 0.5 - left - wide / 2.).abs() - wide / 2. + round;
        let y = (y as f32 + 0.5 - top - high / 2.).abs() - high / 2. + round;
        x.max(0.).hypot(y.max(0.)) + x.max(y).min(0.) - round
    }

    /// The points of a picture that are in it or next to it.
    fn points(&self, more: f32) -> impl Iterator<Item = (u32, u32)> {
        let Place(left, top, wide, high) = *self;
        let within = |v: f32, most: u32| v.clamp(0., most as f32) as u32;
        let (x, y) = (within(left - more, WIDE), within(top - more, HIGH));
        let (to_x, to_y) = (
            within((left + wide + more).ceil(), WIDE),
            within((top + high + more).ceil(), HIGH),
        );
        (y..to_y).flat_map(move |y| (x..to_x).map(move |x| (x, y)))
    }
}

/// Puts a colour over a point, `much` of it from 0 to 1.
fn over(all: &mut RgbaImage, (x, y): (u32, u32), colour: Colour, much: f32) {
    let under = all.get_pixel_mut(x, y);
    for (under, c) in under.0.iter_mut().zip(colour) {
        let was = f32::from(*under);
        *under = (was + (f32::from(c) - was) * much.clamp(0., 1.)).round() as u8;
    }
}

fn fill(all: &mut RgbaImage, place: Place, round: f32, colour: Colour, much: f32) {
    for at in place.points(1.) {
        let inside = (0.5 - place.beyond(round, at.0, at.1)).clamp(0., 1.);
        over(all, at, colour, inside * much);
    }
}

/// A picture as large as its place.
fn fitted(picture: &Picture, place: Place) -> RgbaImage {
    let [wide, high] = [place.2, place.3].map(|v| (v.round() as u32).max(1));
    let picture = drawn(picture);
    match picture.width() >= wide && picture.height() >= high {
        true => thumbnail(&picture, wide, high),
        false => resize(&picture, wide, high, FilterType::CatmullRom),
    }
}

/// `picture`: [`fitted`].
fn put(all: &mut RgbaImage, place: Place, round: f32, picture: &RgbaImage) {
    let Place(left, top, ..) = place;
    for at in place.points(1.) {
        let inside = (0.5 - place.beyond(round, at.0, at.1)).clamp(0., 1.);
        let x = ((at.0 as f32 - left).round().max(0.) as u32).min(picture.width() - 1);
        let y = ((at.1 as f32 - top).round().max(0.) as u32).min(picture.height() - 1);
        let [r, g, b, _] = picture.get_pixel(x, y).0;
        over(all, at, [r, g, b], inside);
    }
}

fn empty(colour: Colour) -> RgbaImage {
    let [r, g, b] = colour;
    RgbaImage::from_pixel(WIDE, HIGH, Rgba([r, g, b, 255]))
}

/// The wall as the panel shows it, on both grounds.
fn wall(covers: &[Picture]) -> [Vec<u8>; 2] {
    let wall = Wall::new(&covers.iter().map(Picture::ratio).collect::<Vec<_>>());
    let first = wall.spot(At { row: 0, column: 0 });
    let from = first.map_or((0., 0.), |s| (s.x, s.y));
    let look = Look {
        x: from.0,
        y: from.1,
        zoom: ZOOM,
    };
    let seen = wall.seen(look, PANEL).into_iter().map(|seen| {
        let [x, y, wide, high] = [seen.x, seen.y, seen.wide, seen.high].map(|v| v * SMALLER);
        let place = Place(x - wide / 2., y - high / 2., wide, high);
        (place, seen.near, fitted(&covers[seen.spot.game], place))
    });
    let seen: Vec<_> = seen.collect();
    [&LIGHT, &DARK].map(|colours| hung(&seen, colours))
}

/// `covers`: where each is, how much it is the one in the middle, and as large as it is seen. What is written in the panel would be
/// too small to be read: there are bars for it.
fn hung(covers: &[(Place, f32, RgbaImage)], colours: &Colours) -> Vec<u8> {
    let mut all = empty(colours.ground);
    for (place, near, cover) in covers {
        if *near > 0.5 {
            let low = Place(place.0, place.1 + 8., place.2, place.3);
            for at in low.points(34.) {
                let far = (low.beyond(6., at.0, at.1).max(0.) / 34.).min(1.);
                over(&mut all, at, [0; 3], 0.26 * (1. - far).powi(2));
            }
        }
        put(&mut all, *place, (4. + 4. * near) * ZOOM, cover);
    }
    let (ends, below) = (HIGH as f32 * 0.69, HIGH as f32 * 0.83);
    for y in ends as u32..HIGH {
        let much = (y as f32 - ends) / (below - ends);
        for x in 0..WIDE {
            over(&mut all, (x, y), colours.ground, much);
        }
    }
    let ink = colours.ink;
    fill(&mut all, Place(24., 316., 104., 10.), 5., ink, 0.9);
    fill(&mut all, Place(24., 333., 68., 6.), 3., ink, 0.32);
    fill(&mut all, Place(450., 314., 28., 28.), 14., ink, 0.1);
    fill(&mut all, Place(486., 314., 56., 28.), 14., ink, 0.1);
    fill(&mut all, Place(550., 314., 66., 28.), 14., ink, 1.);
    fill(
        &mut all,
        Place(568., 325., 30., 6.),
        3.,
        colours.ground,
        0.9,
    );
    framed(all, colours)
}

/// The middle of a picture, as large as the others.
fn photo(file: &Path) -> Option<RgbaImage> {
    let all = open(file)?.decode().ok()?;
    let (wide, high) = (all.width(), all.height());
    let shape = f64::from(WIDE) / f64::from(HIGH);
    let most = |v: f64, most: u32| (v.round() as u32).clamp(1, most.max(1));
    let (w, h) = (
        most(f64::from(high) * shape, wide),
        most(f64::from(wide) / shape, high),
    );
    let seen = all.crop_imm((wide - w) / 2, (high - h) / 2, w, h);
    let mut seen = match w >= WIDE && h >= HIGH {
        true => seen.thumbnail_exact(WIDE, HIGH),
        false => seen.resize_exact(WIDE, HIGH, FilterType::Triangle),
    }
    .to_rgba8();
    for point in seen.pixels_mut() {
        point.0[3] = 255;
    }
    Some(seen)
}

/// ES-DE for whom there is no picture of: the consoles in a row, one of them chosen.
fn carousel() -> RgbaImage {
    const BARS: [Colour; 5] = [
        [0x8d, 0x6a, 0xc8],
        [0x3f, 0x8f, 0xd6],
        [0xd8, 0x48, 0x3c],
        [0x3c, 0xa8, 0x7c],
        [0xd9, 0x9a, 0x2f],
    ];
    let behind = drawn(&dusk());
    let mut all = resize(&behind, WIDE, WIDE * 2 / 3, FilterType::Triangle);
    all = crop_imm(&all, 0, 0, WIDE, HIGH).to_image();
    fill(
        &mut all,
        Place(0., 0., WIDE as f32, HIGH as f32),
        0.,
        [0x10, 0x12, 0x1c],
        0.62,
    );
    fill(
        &mut all,
        Place(0., 99., WIDE as f32, 128.),
        0.,
        [0xf2, 0xf2, 0xf5],
        1.,
    );
    for (n, colour) in BARS.into_iter().enumerate() {
        let from = n as f32 - 2.;
        let (wide, high, much) = match n {
            2 => (132., 50., 1.),
            _ => (92., 32., 0.45),
        };
        let x = WIDE as f32 / 2. + from * 150.;
        let place = Place(x - wide / 2., 163. - high / 2., wide, high);
        fill(&mut all, place, 9., colour, much);
    }
    fill(&mut all, Place(260., 250., 120., 8.), 4., [0xff; 3], 0.85);
    for n in 0..3 {
        let x = 24. + n as f32 * 74.;
        fill(&mut all, Place(x, 334., 10., 10.), 5., [0xff; 3], 0.8);
        fill(&mut all, Place(x + 16., 336., 40., 6.), 3., [0xff; 3], 0.45);
    }
    all
}

/// With round corners and a thin line around it, as a file.
fn framed(mut all: RgbaImage, colours: &Colours) -> Vec<u8> {
    let whole = Place(0., 0., WIDE as f32, HIGH as f32);
    for at in whole.points(0.) {
        let beyond = whole.beyond(ROUND, at.0, at.1);
        // Two points, for the picture is seen smaller than it is.
        let line = (beyond + 2.5).clamp(0., 1.);
        over(&mut all, at, colours.ink, line * 0.15);
        let inside = (0.5 - beyond).clamp(0., 1.);
        all.get_pixel_mut(at.0, at.1).0[3] = (inside * 255.).round() as u8;
    }
    let mut file = Vec::new();
    let done = PngEncoder::new(&mut file).write_image(&all, WIDE, HIGH, ExtendedColorType::Rgba8);
    // It is written to memory, which takes all.
    debug_assert!(done.is_ok());
    file
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kept::tests::Temporary;

    fn size(file: &[u8]) -> (u32, u32) {
        let picture = image::load_from_memory(file).unwrap();
        (picture.width(), picture.height())
    }

    #[test]
    fn they_are_made_again_only_when_something_is_another() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0);
        let make = |theme| Looks::of(&folder, ["a".into()].into(), theme);
        let none = make(None);
        for file in [&none.wall[0], &none.wall[1], &none.es_de] {
            assert_eq!(size(file), (WIDE, HIGH));
            // All of a page's pictures are to fit into 4 MB.
            assert!(file.len() < 1_200_000, "{}", file.len());
        }
        assert_ne!(none.wall[0], none.wall[1]);

        let red = Picture::new(240, 160, |_, _| 0x2020e0);
        folder.put_face("a", Face::Cover, &red).unwrap();
        let one = make(None);
        assert_ne!(one.wall, none.wall);
        assert_eq!(one.es_de, none.es_de);
        let again = make(None);
        assert!(one == again && one != none && one != Looks::blank());
        assert!(Arc::ptr_eq(&one.es_de, &none.es_de));

        let theme = own.0.join("theme.jpg");
        image::RgbImage::from_pixel(400, 300, image::Rgb([20, 200, 40]))
            .save(&theme)
            .unwrap();
        let two = make(Some(theme.clone()));
        assert_eq!(two.wall, one.wall);
        let seen = image::load_from_memory(&two.es_de).unwrap().to_rgba8();
        let [r, g, b, a] = seen.get_pixel(WIDE / 2, HIGH / 2).0;
        assert!(r < 40 && g > 180 && b < 60 && a == 255);
        assert_eq!(seen.get_pixel(0, 0).0[3], 0);
        // One that cannot be read is as none.
        std::fs::write(&theme, "no picture").unwrap();
        assert_eq!(make(Some(theme)).es_de, none.es_de);
    }

    #[test]
    fn a_wall_is_always_full() {
        for has in [0, 1, 5, 6, 14, 15, 24] {
            let covers = vec![Picture::new(160, 144, |_, _| 0); has];
            let all = enough(covers.clone());
            assert!((ENDLESS..=MANY).contains(&all.len()));
            assert!(all.starts_with(&covers));
        }
    }

    /// `FT_KEPT`: what the plug-in keeps. `FT_INTO`: where the pictures go.
    #[test]
    #[ignore = "for looking at them"]
    fn look() {
        let [kept, into] = ["FT_KEPT", "FT_INTO"].map(|v| PathBuf::from(std::env::var(v).unwrap()));
        let program = crate::esde::program(crate::find::EmuDeck::here().as_ref());
        let theme = program.and_then(|p| crate::esde::theme(&p));
        println!("{theme:?}");
        let began = std::time::Instant::now();
        let folder = Folder::new(&kept);
        let games = crate::library::ids(&folder, crate::find::EmuDeck::here().as_ref());
        println!("{} games {:?}", games.len(), began.elapsed());
        let looks = Looks::of(&folder, games, theme);
        println!("{:?}", began.elapsed());
        let none = Looks::of(&Folder::new(&into.join("none")), BTreeSet::new(), None);
        for (name, file) in [
            ("wall-light", &looks.wall[0]),
            ("wall-dark", &looks.wall[1]),
            ("es-de", &looks.es_de),
            ("none-wall", &none.wall[0]),
            ("none-es-de", &none.es_de),
        ] {
            println!("{name} {}", file.len());
            std::fs::write(into.join(format!("{name}.png")), &**file).unwrap();
        }
    }
}

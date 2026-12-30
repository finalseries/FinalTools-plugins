//! The covers as they are drawn, and what a cover gives the window: a colour, and a glow behind what plays.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use gpui::RenderImage;
use image::imageops::{self, FilterType};
use image::{Frame, Rgba, RgbaImage};

/// Small ones that are kept, of some 40 KB each.
const MOST: usize = 240;
/// The glow's size. It is drawn four times as large, which nobody sees.
pub const GLOW: (u32, u32) = (110, 110);
/// The size of what is beside it.
const SIDES: (u32, u32) = (192, 108);

/// What plays.
#[derive(Clone)]
pub struct Large {
    pub key: String,
    pub picture: Arc<RenderImage>,
    pub glow: Arc<RenderImage>,
    /// For beside it in a place as wide as YouTube's pictures. None for one that is wide itself.
    pub sides: Option<Arc<RenderImage>>,
    /// See [`super::theme::tint`].
    pub hue: Option<(f32, f32)>,
    /// The hue there is most of far from that one, if there is enough of any.
    pub other: Option<f32>,
}

enum Small {
    /// With the number of the request: what an earlier one brought may still be on its way to be a picture.
    Asked(u64),
    /// There is none.
    None,
    Here(Arc<RenderImage>),
}

#[derive(Default)]
pub struct Covers {
    /// Each with when it was drawn last.
    small: HashMap<String, (u64, Small)>,
    drawn: u64,
    /// The one before stays until the next is there, so that nothing blinks.
    large: Option<Large>,
    /// The one that was asked for last, and the number of that.
    wanted: Option<(String, u64)>,
}

/// The number of a request, for a small one or a large one. No other window of this process has the same.
fn next() -> u64 {
    static ASKS: AtomicU64 = AtomicU64::new(1);
    ASKS.fetch_add(1, Ordering::Relaxed)
}

impl Covers {
    /// All of the window is about to be drawn again.
    pub fn next_frame(&mut self) {
        self.drawn += 1;
    }

    /// A small one, or the number to ask for it with.
    pub fn small(&mut self, key: &str) -> (Option<Arc<RenderImage>>, Option<u64>) {
        let now = self.drawn;
        match self.small.get_mut(key) {
            Some((at, small)) => {
                *at = now;
                match small {
                    Small::Here(picture) => (Some(picture.clone()), None),
                    _ => (None, None),
                }
            }
            None => {
                let ask = next();
                self.small.insert(key.into(), (now, Small::Asked(ask)));
                (None, Some(ask))
            }
        }
    }

    /// The same without asking.
    pub fn there(&self, key: &str) -> Option<Arc<RenderImage>> {
        match self.small.get(key) {
            Some((_, Small::Here(picture))) => Some(picture.clone()),
            _ => None,
        }
    }

    /// Whether the small one is still waited for by request `ask`.
    pub fn asked(&self, key: &str, ask: u64) -> bool {
        matches!(self.small.get(key), Some((_, Small::Asked(a))) if *a == ask)
    }

    /// What request `ask` brought. The ones that give way for it are given back, to be let go of by the window.
    pub fn came(
        &mut self,
        key: String,
        ask: u64,
        picture: Option<Arc<RenderImage>>,
    ) -> Vec<Arc<RenderImage>> {
        if !self.asked(&key, ask) {
            return Vec::new();
        }
        let small = picture.map_or(Small::None, Small::Here);
        self.small.insert(key, (self.drawn, small));
        let mut gone = Vec::new();
        while self.small.len() > MOST {
            let oldest = self.small.iter().min_by_key(|(_, s)| s.0);
            let Some((key, _)) = oldest else { break };
            let key = key.clone();
            if let Some((_, Small::Here(picture))) = self.small.remove(&key) {
                gone.push(picture);
            }
        }
        gone
    }

    /// What was asked for does not come any more.
    pub fn lost(&mut self) {
        self.small.retain(|_, s| matches!(s.1, Small::Here(_)));
        self.wanted = self.large.as_ref().map(|l| (l.key.clone(), next()));
    }

    pub fn large(&self) -> Option<&Large> {
        self.large.as_ref()
    }

    /// This is the one of what plays, or there is none. The number to ask for it with, unless it was asked for.
    pub fn want(&mut self, key: Option<&str>) -> Option<u64> {
        if self.wanted.as_ref().map(|w| w.0.as_str()) == key {
            return None;
        }
        self.wanted = key.map(|k| (k.into(), next()));
        self.wanted.as_ref().map(|w| w.1)
    }

    /// Whether the large one is `key`, still waited for by request `ask`.
    pub fn wanted(&self, key: &str, ask: u64) -> bool {
        self.wanted
            .as_ref()
            .is_some_and(|w| w.0 == key && w.1 == ask)
    }

    /// Shows this one from now on. The pictures of the one before are given back as in [`Self::came`].
    pub fn show(&mut self, large: Option<Large>) -> Vec<Arc<RenderImage>> {
        let old = std::mem::replace(&mut self.large, large);
        old.map_or_else(Vec::new, |old| {
            let both = [old.picture, old.glow].into_iter();
            both.chain(old.sides).collect()
        })
    }
}

/// `bytes` as it is drawn. This takes a while.
pub fn small(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    Some(drawn(square(read(bytes)?)))
}

/// The middle of it. GPUI would draw the rest too, over what is beside its place.
fn square(picture: RgbaImage) -> RgbaImage {
    let (wide, high) = picture.dimensions();
    let side = wide.min(high);
    if wide == high {
        return picture;
    }
    imageops::crop_imm(&picture, (wide - side) / 2, (high - side) / 2, side, side).to_image()
}

pub fn large(key: String, bytes: &[u8]) -> Option<Large> {
    let picture = read(bytes)?;
    // Only one that is about as wide as a film has a place of its own.
    let picture = match is_wide(&picture) {
        true => picture,
        false => square(picture),
    };
    let (hue, other) = hues(&picture);
    Some(Large {
        key,
        glow: drawn(glow(&picture)),
        sides: sides(&picture).map(drawn),
        hue,
        other,
        picture: drawn(picture),
    })
}

/// None for what is no picture, or one that would take too much memory.
fn read(bytes: &[u8]) -> Option<RgbaImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(2000), Some(2000));
    reader.limits(limits);
    Some(reader.decode().ok()?.into_rgba8())
}

fn drawn(mut picture: RgbaImage) -> Arc<RenderImage> {
    // GPUI has blue first.
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(picture)]))
}

/// The cover as a light without shapes, that fades out to all sides.
fn glow(picture: &RgbaImage) -> RgbaImage {
    let mut few = imageops::thumbnail(picture, 6, 6);
    for pixel in few.pixels_mut() {
        // A dark cover shines too: by its colours, not by how light they are.
        let mut color = gpui::Hsla::from(rgb(*pixel));
        color.l = color.l.clamp(0.5, 0.7);
        color.s = (color.s * 1.3).min(0.8);
        let color = gpui::Rgba::from(color);
        let part = |v: f32| (v * 255.) as u8;
        *pixel = Rgba([part(color.r), part(color.g), part(color.b), 255]);
    }
    let mut glow = imageops::resize(&few, GLOW.0, GLOW.1, FilterType::CatmullRom);
    for (x, y, pixel) in glow.enumerate_pixels_mut() {
        let away = |at: u32, of: u32| (at as f32 + 0.5) / of as f32 * 2. - 1.;
        let away = away(x, GLOW.0).hypot(away(y, GLOW.1));
        let part = (1. - away).clamp(0., 1.);
        // Slow at both ends.
        pixel.0[3] = (part * part * (3. - 2. * part) * 255.) as u8;
    }
    glow
}

fn is_wide(picture: &RgbaImage) -> bool {
    picture.width() * 2 > picture.height() * 3
}

/// The cover without shapes, in its own colours.
fn sides(picture: &RgbaImage) -> Option<RgbaImage> {
    if is_wide(picture) {
        return None;
    }
    let few = imageops::thumbnail(picture, 8, 8);
    let (wide, high) = SIDES;
    Some(imageops::resize(&few, wide, high, FilterType::CatmullRom))
}

fn rgb(Rgba([r, g, b, _]): Rgba<u8>) -> gpui::Rgba {
    let part = |v: u8| f32::from(v) / 255.;
    gpui::Rgba {
        r: part(r),
        g: part(g),
        b: part(b),
        a: 1.,
    }
}

/// The hue there is most of, and how strong it is; from 0 to 1. None when there is hardly any colour. And another one that is
/// far from it, if the cover has one.
fn hues(picture: &RgbaImage) -> (Option<(f32, f32)>, Option<f32>) {
    const PARTS: usize = 24;
    let few = imageops::thumbnail(picture, 32, 32);
    // By hue: how much of it, and the sums of the hues and saturations so weighted.
    let mut parts = [(0f32, 0f32, 0f32); PARTS];
    for pixel in few.pixels() {
        let color = rgb(*pixel);
        let (most, least) = (
            color.r.max(color.g).max(color.b),
            color.r.min(color.g).min(color.b),
        );
        // What is nearly black or white has a hue that nobody sees.
        let weight = most - least;
        let color = gpui::Hsla::from(color);
        let part = &mut parts[(color.h * PARTS as f32) as usize % PARTS];
        part.0 += weight;
        part.1 += weight * color.h;
        part.2 += weight * color.s;
    }
    let all: f32 = parts.iter().map(|p| p.0).sum();
    let most = |parts: &mut dyn Iterator<Item = (f32, f32, f32)>| {
        let most = parts.max_by(|a, b| a.0.total_cmp(&b.0));
        most.map_or((0., 0., 0.), |m| (m.0, m.1 / m.0, m.2 / m.0))
    };
    let first = most(&mut parts.into_iter());
    let pixels = (few.width() * few.height()) as f32;
    if first.0 / pixels <= 0.02 {
        return (None, None);
    }
    let far = |p: &(f32, f32, f32)| {
        let apart = (p.1 / p.0 - first.1).abs();
        apart.min(1. - apart) >= 0.19
    };
    let second = most(&mut parts.into_iter().filter(far));
    let other = (second.0 > all * 0.08).then_some(second.1);
    (Some((first.1, first.2)), other)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hue(picture: &RgbaImage) -> Option<(f32, f32)> {
        hues(picture).0
    }

    fn plain(color: [u8; 3]) -> RgbaImage {
        RgbaImage::from_pixel(64, 64, Rgba([color[0], color[1], color[2], 255]))
    }

    #[test]
    fn a_colour_comes_from_what_has_one() {
        let (hue_, _) = hue(&plain([200, 30, 30])).unwrap();
        assert!(!(0.04..0.96).contains(&hue_), "{hue_}");
        let (blue, _) = hue(&plain([40, 60, 180])).unwrap();
        assert!((0.6..0.7).contains(&blue), "{blue}");
        for none in [[0, 0, 0], [255, 255, 255], [128, 128, 128], [30, 29, 28]] {
            assert_eq!(hue(&plain(none)), None);
        }
        // A black cover with something red on it.
        let mut spot = plain([5, 5, 5]);
        for (_, _, p) in spot.enumerate_pixels_mut().filter(|p| p.0 < 10) {
            *p = Rgba([220, 20, 20, 255]);
        }
        assert!(hue(&spot).is_some());
        assert_eq!(hues(&spot).1, None);
        for (_, _, p) in spot.enumerate_pixels_mut().filter(|p| p.0 > 58) {
            *p = Rgba([20, 40, 220, 255]);
        }
        let blue = hues(&spot).1.unwrap();
        assert!((0.6..0.7).contains(&blue), "{blue}");
        let glow = glow(&spot);
        assert_eq!((glow.get_pixel(0, 0).0[3], glow.dimensions()), (0, GLOW));
        assert!(glow.get_pixel(55, 55).0[3] > 240);
    }

    #[test]
    fn only_a_cover_that_is_not_wide_needs_something_beside_it() {
        let of = |wide, high| RgbaImage::from_pixel(wide, high, Rgba([200, 30, 30, 255]));
        assert!(sides(&of(1280, 720)).is_none());
        let sides = sides(&of(500, 500)).unwrap();
        assert_eq!(sides.dimensions(), SIDES);
        assert_eq!(sides.get_pixel(3, 3), &Rgba([200, 30, 30, 255]));
    }

    #[test]
    fn a_small_one_is_square() {
        let wide = RgbaImage::from_fn(6, 2, |x, _| Rgba([x as u8, 0, 0, 255]));
        let all: Vec<_> = square(wide).pixels().map(|p| p.0[0]).collect();
        assert_eq!(all, [2, 3, 2, 3]);
        assert_eq!(square(RgbaImage::new(3, 8)).dimensions(), (3, 3));
    }

    #[test]
    fn a_picture_is_read_or_left() {
        let photo = include_bytes!("../../../../testdata/photo.jpg");
        assert!(small(photo).is_some() && large("k".into(), photo).is_some());
        assert!(small(b"none").is_none());
    }

    #[test]
    fn each_is_asked_for_once_and_the_oldest_give_way() {
        let mut covers = Covers::default();
        let picture = || Some(drawn(plain([1, 2, 3])));
        assert!(covers.small("a").1.is_some());
        assert!(covers.small("a").1.is_none());
        // The connection broke before it came.
        covers.lost();
        let come = |covers: &mut Covers, key: &str, picture| {
            let ask = covers.small(key).1.unwrap();
            covers.came(key.into(), ask, picture)
        };
        come(&mut covers, "a", picture());
        covers.lost();
        assert!(covers.small("a").0.is_some());
        come(&mut covers, "b", None);
        let (none, ask) = covers.small("b");
        assert!(none.is_none() && ask.is_none());
        for n in 0..MOST - 2 {
            covers.next_frame();
            assert!(come(&mut covers, &n.to_string(), picture()).is_empty());
        }
        covers.small("b");
        assert_eq!(come(&mut covers, "c", picture()).len(), 1);
        assert!(covers.small("a").1.is_some());
    }

    #[test]
    fn what_an_earlier_request_brought_is_not_taken() {
        let mut covers = Covers::default();
        let first = covers.small("a").1.unwrap();
        covers.lost();
        let second = covers.small("a").1.unwrap();
        covers.came("a".into(), first, None);
        assert!(covers.asked("a", second), "it is still waited for");
        covers.came("a".into(), second, Some(drawn(plain([1, 2, 3]))));
        covers.came("a".into(), first, None);
        assert!(covers.small("a").0.is_some());
        // The large one too: to another song and back again.
        let first = covers.want(Some("a")).unwrap();
        assert!(covers.want(Some("a")).is_none());
        assert!(covers.want(Some("b")).is_some());
        let last = covers.want(Some("a")).unwrap();
        assert!(!covers.wanted("a", first) && covers.wanted("a", last));
        assert!(!covers.wanted("b", last));
        let new = || Covers::default().want(Some("a")).unwrap();
        assert_ne!(new(), new(), "the first ones of two windows");
        covers.lost();
        assert!(!covers.wanted("a", last) && covers.want(Some("a")).is_some());
        let photo = include_bytes!("../../../../testdata/photo.jpg");
        assert!(covers.show(large("a".into(), photo)).is_empty());
        assert!(covers.want(None).is_none());
        assert_eq!(covers.show(None).len(), 3, "all are let go of");
    }
}

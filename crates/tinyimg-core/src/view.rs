//! The same part of a picture before and after, pixel for pixel, for the person to judge the loss by. A whole picture made
//! small enough for a panel would hide what the compression did.

use image::metadata::Orientation;
use image::{DynamicImage, RgbaImage};

use crate::{decode, resize, Error, Image, Metadata};

/// The transparent line between the two, in pixels.
const BETWEEN: u32 = 4;

/// A PNG of two halves. On the right the part of `after` with the most in it, `width` by `height` pixels at most; on the
/// left the same part of `before`, brought to the same size when `after` has fewer pixels. Both the way round a viewer
/// shows them, each by its own EXIF.
pub fn compare(before: &[u8], after: &[u8], width: u32, height: u32) -> Result<Vec<u8>, Error> {
    let (old, new) = (shown(before)?, shown(after)?);
    let (w, h) = (width.clamp(1, new.width), height.clamp(1, new.height));
    let (x, y) = busiest(&new, w, h);
    let scale =
        |v: u32, from: u32, to: u32| (u64::from(v) * u64::from(to) / u64::from(from.max(1))) as u32;
    let (ow, oh) = (
        scale(w, new.width, old.width).clamp(1, old.width),
        scale(h, new.height, old.height).clamp(1, old.height),
    );
    let (ox, oy) = (
        scale(x, new.width, old.width).min(old.width - ow),
        scale(y, new.height, old.height).min(old.height - oh),
    );
    let mut part = crop(&old, ox, oy, ow, oh);
    if (ow, oh) != (w, h) {
        part = resize::to(&part, w, h);
    }
    let (left, right) = (pixels(part)?, pixels(crop(&new, x, y, w, h))?);
    let mut both = RgbaImage::new(2 * w + BETWEEN, h);
    image::imageops::replace(&mut both, &left, 0, 0);
    image::imageops::replace(&mut both, &right, i64::from(w + BETWEEN), 0);
    let both = Image {
        width: both.width(),
        height: h,
        rgba: both.into_raw(),
    };
    Ok(crate::png_codec::encode_lossless(
        &both,
        &Metadata::default(),
    ))
}

/// The picture the way round a viewer shows it.
fn shown(bytes: &[u8]) -> Result<Image, Error> {
    let decoded = decode(bytes)?;
    let exif = decoded.meta.exif.as_deref();
    match exif.and_then(Orientation::from_exif_chunk) {
        None | Some(Orientation::NoTransforms) => Ok(decoded.image),
        Some(turn) => {
            let mut turned = DynamicImage::ImageRgba8(pixels(decoded.image)?);
            turned.apply_orientation(turn);
            let turned = turned.into_rgba8();
            Ok(Image {
                width: turned.width(),
                height: turned.height(),
                rgba: turned.into_raw(),
            })
        }
    }
}

fn pixels(image: Image) -> Result<RgbaImage, Error> {
    RgbaImage::from_raw(image.width, image.height, image.rgba)
        .ok_or_else(|| Error::Encode("size mismatch".into()))
}

fn crop(image: &Image, x: u32, y: u32, width: u32, height: u32) -> Image {
    let row = |y: u32| {
        let at = (y as usize * image.width as usize + x as usize) * 4;
        &image.rgba[at..at + width as usize * 4]
    };
    Image {
        width,
        height,
        rgba: (y..y + height).flat_map(row).copied().collect(),
    }
}

/// Where in a five by five grid of places a part of this size has the most difference between neighbours. The middle, when
/// all are alike.
fn busiest(image: &Image, width: u32, height: u32) -> (u32, u32) {
    let place = |i: u32, room: u32| (u64::from(room) * u64::from(i) / 4) as u32;
    let (right, down) = (image.width - width, image.height - height);
    let detail = |x: u32, y: u32| -> u64 {
        let at = |x: u32, y: u32| {
            let i = (y as usize * image.width as usize + x as usize) * 4;
            let p = &image.rgba[i..i + 4];
            i64::from(p[0]) + 2 * i64::from(p[1]) + i64::from(p[2])
        };
        let mut sum = 0;
        for y in (y..y + height).step_by(3) {
            for x in (x..x + width - 1).step_by(3) {
                sum += at(x, y).abs_diff(at(x + 1, y));
            }
        }
        sum
    };
    let mut best = (place(2, right), place(2, down));
    let mut most = detail(best.0, best.1);
    for j in 0..5 {
        for i in 0..5 {
            let here = (place(i, right), place(j, down));
            let much = detail(here.0, here.1);
            if much > most {
                (best, most) = (here, much);
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::fixtures::*;
    use crate::testing::*;
    use crate::{compress, Options, Outcome};

    fn png(image: &Image) -> Vec<u8> {
        crate::png_codec::encode_lossless(image, &Metadata::default())
    }

    /// The two halves of a view.
    fn halves(view: &[u8]) -> (Image, Image) {
        let both = decode(view).unwrap().image;
        let w = (both.width - BETWEEN) / 2;
        let half = |x| crop(&both, x, 0, w, both.height);
        (half(0), half(w + BETWEEN))
    }

    #[test]
    fn both_show_the_same_part_at_the_same_size() {
        let mut big = gradient(900, 600, false);
        // Something to see, in the lower right.
        for y in 400..600 {
            for x in 600..900 {
                let v = if (x / 2 + y / 2) % 2 == 0 { 0 } else { 255 };
                big.rgba[(y * 900 + x) * 4..][..3].fill(v);
            }
        }
        let (a, b) = halves(&compare(&png(&big), &png(&big), 300, 160).unwrap());
        assert_eq!(a, b);
        assert_eq!((a.width, a.height), (300, 160));
        assert!(
            a.pixels().filter(|p| p[0] == 0 && p[2] == 0).count() > 5_000,
            "the busy part"
        );
        let small = resize::within(&big, 450).unwrap();
        let (a, b) = halves(&compare(&png(&big), &png(&small), 300, 160).unwrap());
        assert_eq!((a.width, a.height), (300, 160));
        assert!(psnr(&a, &b) > 25.0, "{}", psnr(&a, &b));
    }

    #[test]
    fn a_picture_smaller_than_the_part_is_shown_whole_and_the_way_a_viewer_turns_it() {
        let input = jpeg_with_exif_and_icc(6);
        let (_, b) = halves(&compare(&input, &input, 300, 160).unwrap());
        assert_eq!((b.width, b.height), (2, 4));
    }

    /// Regression: both were turned as the result says, so one whose pixels another program had turned for good stood
    /// beside an original on its head.
    #[test]
    fn each_is_turned_as_it_says_itself() {
        let turned = |orientation| shown(&jpeg_with_exif_and_icc(orientation)).unwrap();
        let input = jpeg_with_exif_and_icc(3);
        let (a, b) = halves(&compare(&input, &png(&turned(3)), 300, 160).unwrap());
        assert_eq!(a, b);
        assert_ne!(a, turned(1), "it is turned at all");
    }

    #[test]
    fn what_compress_gives_can_be_compared() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/");
        let input = std::fs::read(format!("{dir}photo.jpg")).unwrap();
        let options = Options {
            max_side: Some(200),
            ..Options::default()
        };
        let Ok(Outcome::Shrunk { bytes, .. }) = compress(&input, &options) else {
            panic!()
        };
        let (a, b) = halves(&compare(&input, &bytes, 300, 160).unwrap());
        assert_eq!((a.width, a.height), (b.width, b.height));
        assert!(psnr(&a, &b) > 20.0, "{}", psnr(&a, &b));
    }
}

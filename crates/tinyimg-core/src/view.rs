//! The same part of a picture before and after, pixel for pixel, for the person to judge the loss by. A whole picture made
//! small enough for a panel would hide what the compression did.

use image::metadata::Orientation;
use image::{DynamicImage, RgbaImage};

use crate::{decode, resize, Error, Image};

/// The transparent line between the two, in pixels.
const BETWEEN: u32 = 4;

/// A PNG of two halves. On the right the part of `after` with the most in it, `width` by `height` pixels at most; on the
/// left the same part of `before`, brought to the same size when `after` has fewer pixels. Both the way round a viewer
/// shows them, each by its own EXIF.
pub fn compare(before: &[u8], after: &[u8], width: u32, height: u32) -> Result<Vec<u8>, Error> {
    // Keep only the result's crop while decoding the original. Two full inputs can exceed the panel's pixel budget.
    let new = shown(after)?;
    let target = (new.width, new.height);
    let (w, h) = (width.clamp(1, new.width), height.clamp(1, new.height));
    let (x, y) = busiest(&new, w, h);
    let part = |image: &Image| pixels(crop(image, x, y, w, h));
    let right = part(&new)?;
    drop(new);
    let old = shown(before)?;
    // The whole of it, as the result was made: a part cut out first would start and end between two pixels.
    let left = if (old.width, old.height) == target {
        part(&old)?
    } else {
        part(&resize::to(&old, target.0, target.1))?
    };
    drop(old);
    let mut both = RgbaImage::new(2 * w + BETWEEN, h);
    image::imageops::replace(&mut both, &left, 0, 0);
    image::imageops::replace(&mut both, &right, i64::from(w + BETWEEN), 0);
    preview_png(&both).map_err(|e| Error::Encode(e.to_string()))
}

/// The panel needs the pixels right away. Only saved files need the search for the smallest PNG.
fn preview_png(image: &RgbaImage) -> Result<Vec<u8>, png::EncodingError> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, image.width(), image.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(image.as_raw())?;
    writer.finish()?;
    Ok(bytes)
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
        let (right, bottom) = (x + width, y + height);
        let mut sum = 0;
        for y in (y..bottom).step_by(3) {
            for x in (x..right).step_by(3) {
                let here = at(x, y);
                if x + 1 < right {
                    sum += here.abs_diff(at(x + 1, y));
                }
                if y + 1 < bottom {
                    sum += here.abs_diff(at(x, y + 1));
                }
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
    use crate::{compress, Metadata, Options, Outcome};

    fn png(image: &Image) -> Vec<u8> {
        crate::png_codec::encode_lossless(image, &Metadata::default())
    }

    #[test]
    fn preview_keeps_hidden_colour_partial_alpha_and_the_transparent_gap() {
        let left = flat(2, 1, &[[17, 33, 99, 0]]);
        let right = flat(2, 1, &[[31, 95, 3, 128]]);
        let view = compare(&png(&left), &png(&right), 300, 160).unwrap();
        let both = decode(&view).unwrap().image;
        assert_eq!((both.width, both.height), (8, 1));
        assert_eq!(both.rgba, [left.rgba, vec![0; 16], right.rgba].concat());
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

    /// Regression: the part of the original was cut out at whole pixels and then stretched.
    #[test]
    fn a_result_a_pixel_smaller_is_beside_the_very_same_part() {
        let big = gradient(601, 401, false);
        let small = resize::within(&big, 600).unwrap();
        let (a, b) = halves(&compare(&png(&big), &png(&small), 300, 160).unwrap());
        assert_eq!(a, b);
    }

    /// Regression: only neighbours in a row were compared, so lines across the picture were nothing to see.
    #[test]
    fn lines_across_the_picture_are_something_to_see() {
        let lines = |width: u32, height: u32| {
            let mut image = flat(width, height, &[[128, 128, 128, 255]]);
            for y in height * 3 / 4..height {
                let v = if y % 2 == 0 { 0 } else { 255 };
                let at = (y * width * 4) as usize;
                for pixel in image.rgba[at..at + width as usize * 4]
                    .as_chunks_mut::<4>()
                    .0
                {
                    pixel[..3].fill(v);
                }
            }
            image
        };
        assert_eq!(busiest(&lines(400, 400), 100, 100).1, 300);
        assert_eq!(busiest(&lines(1, 400), 1, 100), (0, 300));
        assert_eq!(busiest(&flat(400, 1, &[[9; 4]]), 100, 1), (150, 0));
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

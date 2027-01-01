//! Pictures on their way into a document.

use std::fs::File;
use std::io::{Cursor, Read};
use std::path::Path;

use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use lang::{trf, Spoken};

use crate::reason;

/// Larger files are no pictures for a document.
const LARGEST: u64 = 64 << 20;

/// The bytes of a picture file, or why they cannot be had.
pub fn load(path: &Path) -> Result<Vec<u8>, Spoken> {
    let no = |e: std::io::Error| {
        Spoken::of(|| {
            trf!(
                "图片读不出来：{}",
                "Couldn’t read the image. {}",
                reason(&e)
            )
        })
    };
    let file = File::open(path).map_err(no)?;
    let size = file.metadata().map_err(no)?.len();
    let mut bytes = Vec::new();
    // It may grow while it is read.
    let mut file = file.take(LARGEST + 1);
    if size <= LARGEST {
        file.read_to_end(&mut bytes).map_err(no)?;
    }
    if size > LARGEST || bytes.len() as u64 > LARGEST {
        return Err(Spoken::of(|| {
            trf!(
                "图片有 {} MB，太大了",
                "The image is {} MB, which is too large",
                size >> 20
            )
        }));
    }
    Ok(bytes)
}

/// A picture as Word and PDF files can have it: the bytes of a PNG or JPEG file, which of them it is, and how many
/// pixels it has.
pub fn ready(bytes: &[u8]) -> Option<(Vec<u8>, &'static str, (u32, u32))> {
    let (kind, turned, image) = read(bytes)?;
    let size = (image.width(), image.height());
    let end = match kind {
        ImageFormat::Jpeg => "jpeg",
        _ => "png",
    };
    if !turned && matches!(kind, ImageFormat::Jpeg | ImageFormat::Png) {
        return Some((bytes.to_vec(), end, size));
    }
    let mut out = Cursor::new(Vec::new());
    if kind == ImageFormat::Jpeg {
        let coder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92);
        image.to_rgb8().write_with_encoder(coder).ok()?;
    } else {
        image.write_to(&mut out, ImageFormat::Png).ok()?;
    }
    Some((out.into_inner(), end, size))
}

/// The picture as it is meant to be seen, and whether it had to be turned for that, as those of a phone.
pub fn read(bytes: &[u8]) -> Option<(ImageFormat, bool, DynamicImage)> {
    let mut reader = ImageReader::new(Cursor::new(bytes));
    let mut limits = Limits::default();
    limits.max_alloc = Some(512 << 20);
    reader.limits(limits);
    let reader = reader.with_guessed_format().ok()?;
    let kind = reader.format()?;
    let mut decoder = reader.into_decoder().ok()?;
    let way = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(way);
    Some((kind, way != Orientation::NoTransforms, image))
}

/// A signature as a PNG file with nothing behind its ink: one that was photographed or scanned has paper there.
pub fn ink(bytes: &[u8]) -> Option<Vec<u8>> {
    let (_, _, image) = read(bytes)?;
    let mut image = image.thumbnail(1600, 1600).to_rgba8();
    if image.pixels().all(|p| p.0[3] > 250) {
        let light = |p: &image::Rgba<u8>| {
            let [r, g, b, _] = p.0.map(u32::from);
            (r * 3 + g * 6 + b) / 10
        };
        let mut all: Vec<u32> = image.pixels().map(light).collect();
        all.sort_unstable();
        // Most of it is paper; the darkest part is ink.
        let paper = all[all.len() * 7 / 10] as f32;
        let ink = all[all.len() / 200] as f32;
        if paper - ink > 40. {
            for pixel in image.pixels_mut() {
                let there = (paper * 0.93 - light(pixel) as f32) / (paper * 0.93 - ink) * 1.6;
                pixel.0[3] = (there.clamp(0., 1.) * 255.) as u8;
            }
        }
    }
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

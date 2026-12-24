//! Pictures on their way into a document.

use std::io::Cursor;

use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};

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

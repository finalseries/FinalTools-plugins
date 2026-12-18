//! From bytes to [`Image`]: the format from the first bytes, then the crate for that format.

use std::io::Cursor;

use image::ImageDecoder;

use crate::{Error, Format, Image, Unsupported, MAX_PIXELS};

/// What [`decode`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoded {
    pub format: Format,
    pub image: Image,
    /// Whether `image` holds the file's pixels exactly. False for a 16-bit PNG (reduced to 8 bits) and for a
    /// JPEG (whose pixels are a decoder's rounding anyway); a lossless rewrite is honest only when this is true.
    pub exact: bool,
}

/// The format by its signature: PNG's eight bytes, JPEG's `FF D8 FF`, WebP's `RIFF....WEBP`.
pub fn sniff(bytes: &[u8]) -> Option<Format> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some(Format::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(Format::Jpeg)
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(Format::WebP)
    } else {
        None
    }
}

fn check_size(width: u32, height: u32) -> Result<(), Error> {
    if width == 0 || height == 0 {
        return Err(Error::Decode("empty picture".into()));
    }
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(Error::TooLarge { width, height });
    }
    Ok(())
}

pub fn decode(bytes: &[u8]) -> Result<Decoded, Error> {
    match sniff(bytes).ok_or(Error::Unrecognised)? {
        Format::Png => decode_png(bytes),
        Format::Jpeg => decode_jpeg(bytes),
        Format::WebP => decode_webp(bytes),
    }
}

fn decode_png(bytes: &[u8]) -> Result<Decoded, Error> {
    let limits = png::Limits { bytes: (MAX_PIXELS * 4 + (1 << 20)) as usize };
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), limits);
    decoder.set_ignore_text_chunk(true);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|e| Error::Decode(e.to_string()))?;
    let info = reader.info();
    check_size(info.width, info.height)?;
    if info.animation_control.is_some() {
        return Err(Error::Unsupported(Unsupported::Animated));
    }
    let exact = info.bit_depth != png::BitDepth::Sixteen;
    let mut buf = vec![0u8; reader.output_buffer_size().ok_or_else(|| Error::Decode("size overflow".into()))?];
    let out = reader.next_frame(&mut buf).map_err(|e| Error::Decode(e.to_string()))?;
    let n = (out.width * out.height) as usize;
    let rgba: Vec<u8> = match out.color_type {
        png::ColorType::Rgba => buf[..n * 4].to_vec(),
        png::ColorType::Rgb => buf[..n * 3].as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::Grayscale => buf[..n].iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf[..n * 2].as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Indexed => return Err(Error::Decode("palette not expanded".into())),
    };
    let image = Image::new(out.width, out.height, rgba).ok_or_else(|| Error::Decode("size mismatch".into()))?;
    Ok(Decoded { format: Format::Png, image, exact })
}

fn decode_jpeg(bytes: &[u8]) -> Result<Decoded, Error> {
    let mut decoder = image::codecs::jpeg::JpegDecoder::new(Cursor::new(bytes)).map_err(|e| Error::Decode(e.to_string()))?;
    let (width, height) = decoder.dimensions();
    check_size(width, height)?;
    // A camera's JPEG is stored as shot and carries the way to turn it; the re-encode keeps no metadata, so the
    // pixels are turned instead.
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut dynamic = image::DynamicImage::from_decoder(decoder).map_err(|e| Error::Decode(e.to_string()))?;
    dynamic.apply_orientation(orientation);
    let rgba = dynamic.into_rgba8();
    let (width, height) = rgba.dimensions();
    let image = Image::new(width, height, rgba.into_raw()).ok_or_else(|| Error::Decode("size mismatch".into()))?;
    Ok(Decoded { format: Format::Jpeg, image, exact: false })
}

fn decode_webp(bytes: &[u8]) -> Result<Decoded, Error> {
    let mut decoder = image_webp::WebPDecoder::new(Cursor::new(bytes)).map_err(|e| Error::Decode(e.to_string()))?;
    let (width, height) = decoder.dimensions();
    check_size(width, height)?;
    if decoder.is_animated() {
        return Err(Error::Unsupported(Unsupported::Animated));
    }
    let mut buf = vec![0u8; decoder.output_buffer_size().ok_or_else(|| Error::Decode("size overflow".into()))?];
    decoder.read_image(&mut buf).map_err(|e| Error::Decode(e.to_string()))?;
    let rgba = if decoder.has_alpha() { buf } else { buf.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect() };
    let image = Image::new(width, height, rgba).ok_or_else(|| Error::Decode("size mismatch".into()))?;
    // A lossy WebP's pixels are a decoder's output too, but re-encoding them losslessly keeps them as they are.
    Ok(Decoded { format: Format::WebP, image, exact: true })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signature_decides_not_the_name() {
        assert_eq!(sniff(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0]), Some(Format::Png));
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0]), Some(Format::Jpeg));
        assert_eq!(sniff(b"RIFF\x00\x00\x00\x00WEBPVP8 "), Some(Format::WebP));
        assert_eq!(sniff(b"RIFF\x00\x00\x00\x00WAVE"), None);
        assert_eq!(sniff(b""), None);
        assert_eq!(sniff(b"GIF89a"), None);
    }

    #[test]
    fn a_jpeg_is_turned_the_way_its_exif_says() {
        // A 4x2 picture, left half red, right half blue, stored with orientation 6 (rotate 90 clockwise to view).
        let mut rgb = Vec::new();
        for _ in 0..2 {
            rgb.extend_from_slice(&[255, 0, 0, 255, 0, 0, 0, 0, 255, 0, 0, 255]);
        }
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 100).encode(&rgb, 4, 2, image::ExtendedColorType::Rgb8).unwrap();
        // An APP1 Exif segment with one IFD entry: tag 0x0112 Orientation, SHORT, count 1, value 6.
        let tiff: Vec<u8> = {
            let mut t = vec![b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0];
            t.extend_from_slice(&[0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0]);
            t.extend_from_slice(&[0, 0, 0, 0]);
            t
        };
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend_from_slice(&tiff);
        let mut with_exif = jpeg[..2].to_vec();
        with_exif.extend_from_slice(&[0xFF, 0xE1]);
        with_exif.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
        with_exif.extend_from_slice(&app1);
        with_exif.extend_from_slice(&jpeg[2..]);
        let d = decode(&with_exif).unwrap();
        assert_eq!((d.image.width, d.image.height), (2, 4), "turned on its side");
        let top_left = &d.image.rgba[..4];
        let bottom_left = &d.image.rgba[(3 * 2) * 4..(3 * 2) * 4 + 4];
        assert!(top_left[0] > 200 && top_left[2] < 60, "red ends up at the top: {top_left:?}");
        assert!(bottom_left[2] > 200 && bottom_left[0] < 60, "blue at the bottom: {bottom_left:?}");
        assert!(!d.exact);
    }
}

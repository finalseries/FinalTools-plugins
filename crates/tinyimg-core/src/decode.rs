//! From bytes to [`Image`]: the format from the first bytes, then the crate for that format. The metadata that
//! changes how the pixels are to be shown comes along in [`Metadata`], so the encoder can write it back.

use std::io::Cursor;

use image::ImageDecoder;

use crate::{Error, Format, Image, Unsupported, MAX_PIXELS, MAX_SIDE};

/// What [`decode`] found.
#[derive(Clone, Debug, PartialEq)]
pub struct Decoded {
    pub format: Format,
    pub image: Image,
    /// Whether `image` holds the file's pixels exactly. False for a 16-bit PNG (reduced to 8 bits) and for a
    /// JPEG (whose pixels are a decoder's rounding anyway); a lossless rewrite is honest only when this is true.
    pub exact: bool,
    pub meta: Metadata,
}

/// The parts of a file besides its pixels that the output keeps, each as the format stores it. Nothing here is
/// interpreted: an EXIF orientation stays an EXIF orientation and the pixels stay as stored, so a viewer turns and
/// colours the output exactly as it did the input.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Metadata {
    /// The ICC profile (PNG `iCCP` inflated, JPEG APP2, WebP `ICCP`). For a PNG this is for reading only: the
    /// chunk itself is in `png_chunks`.
    pub icc: Option<Vec<u8>>,
    /// EXIF from the TIFF header on (PNG `eXIf`, JPEG APP1 without its `Exif\0\0` prefix, WebP `EXIF`). For a PNG
    /// this is for reading only, as `icc` is.
    pub exif: Option<Vec<u8>>,
    /// XMP; only WebP carries it in and out here.
    pub xmp: Option<Vec<u8>>,
    /// A PNG's chunks that change how its pixels are shown, whole (length, type, data, CRC) and in file order:
    /// `gAMA`, `cHRM`, `sRGB`, `iCCP`, `cICP`, `mDCV`, `cLLI`, and `eXIf`. The PNG encoder writes them back byte
    /// for byte right after `IHDR`, where every one of them may stand.
    pub png_chunks: Vec<u8>,
    /// A JPEG that stores its colour at half the size each way (4:2:0), as most cameras do.
    pub half_colour: bool,
}

/// The channels an ICC profile is written for, which the encoder has to keep to: a `GRAY` profile on a colour
/// file, or an `RGB ` one on a grey file, is a profile for other pixels than the ones it is attached to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Channels {
    /// No profile: grey or colour, whichever is narrower.
    Any,
    Grey,
    Colour,
}

impl Metadata {
    /// The channels the profile asks for, from its header's colour space (bytes 16 to 19). A profile for any other
    /// space (CMYK, Lab, ...) describes pixels this crate does not write, so the file is refused.
    pub(crate) fn channels(&self) -> Result<Channels, Error> {
        match self.icc.as_deref().map(|p| p.get(16..20)) {
            None => Ok(Channels::Any),
            Some(Some(b"GRAY")) => Ok(Channels::Grey),
            Some(Some(b"RGB ")) => Ok(Channels::Colour),
            Some(_) => Err(Error::Unsupported(Unsupported::ColourMetadata)),
        }
    }
}

/// The PNG chunks [`Metadata::png_chunks`] keeps.
const KEPT_PNG_CHUNKS: [&[u8; 4]; 8] = [
    b"gAMA", b"cHRM", b"sRGB", b"iCCP", b"cICP", b"mDCV", b"cLLI", b"eXIf",
];

/// The [`KEPT_PNG_CHUNKS`] of a PNG the decoder has already read, copied whole.
fn kept_png_chunks(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = 8;
    while let Some(head) = bytes.get(at..at + 8) {
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let Some(end) = at
            .checked_add(12)
            .and_then(|n| n.checked_add(len))
            .filter(|&e| e <= bytes.len())
        else {
            break;
        };
        let kind = &head[4..8];
        if KEPT_PNG_CHUNKS.iter().any(|k| &k[..] == kind) {
            out.extend_from_slice(&bytes[at..end]);
        }
        if kind == b"IEND" {
            break;
        }
        at = end;
    }
    out
}

/// What [`probe`] reads from a header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Probe {
    pub format: Format,
    pub width: u32,
    pub height: u32,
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

fn check_size(width: u32, height: u32, pixels: u64) -> Result<(), Error> {
    if width == 0 || height == 0 {
        return Err(Error::Decode("empty picture".into()));
    }
    if width > MAX_SIDE || height > MAX_SIDE || u64::from(width) * u64::from(height) > pixels {
        return Err(Error::TooLarge { width, height });
    }
    Ok(())
}

fn limits(pixels: u64) -> png::Limits {
    png::Limits {
        bytes: (pixels * 4 + (1 << 20)) as usize,
    }
}

/// Whether the file is an animation by its own chunks: a PNG with an `acTL` chunk (APNG), or a WebP whose `VP8X`
/// header sets the animation flag or that has an `ANIM` or `ANMF` chunk. Read from the bytes before any decoder,
/// which might show the first frame and so make a still picture of an animation without a word.
pub fn is_animated(bytes: &[u8]) -> bool {
    let u32_at = |at: usize, big: bool| -> Option<usize> {
        let b: [u8; 4] = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if big {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        } as usize)
    };
    match sniff(bytes) {
        Some(Format::Png) => {
            let mut at = 8;
            while let (Some(len), Some(kind)) = (u32_at(at, true), bytes.get(at + 4..at + 8)) {
                match kind {
                    b"acTL" => return true,
                    b"IEND" => break,
                    _ => {}
                }
                let Some(next) = len.checked_add(12).and_then(|n| n.checked_add(at)) else {
                    break;
                };
                at = next;
            }
            false
        }
        Some(Format::WebP) => {
            if bytes.get(12..16) == Some(b"VP8X")
                && bytes.get(20).is_some_and(|flags| flags & 0x02 != 0)
            {
                return true;
            }
            let mut at = 12;
            while let (Some(kind), Some(size)) = (bytes.get(at..at + 4), u32_at(at + 4, false)) {
                if kind == b"ANIM" || kind == b"ANMF" {
                    return true;
                }
                let Some(next) = size
                    .checked_add(8 + (size & 1))
                    .and_then(|n| n.checked_add(at))
                else {
                    break;
                };
                at = next;
            }
            false
        }
        _ => false,
    }
}

/// The format and the size from the header alone, with the same size limits as [`decode`]; no pixel is decoded.
/// An animation is refused here already, so it is neither compressed nor uploaded.
pub fn probe(bytes: &[u8]) -> Result<Probe, Error> {
    let format = sniff(bytes).ok_or(Error::Unrecognised)?;
    if is_animated(bytes) {
        return Err(Error::Unsupported(Unsupported::Animated));
    }
    let (width, height) = match format {
        Format::Png => {
            let reader = png::Decoder::new_with_limits(Cursor::new(bytes), limits(MAX_PIXELS))
                .read_info()
                .map_err(|e| Error::Decode(e.to_string()))?;
            (reader.info().width, reader.info().height)
        }
        Format::Jpeg => image::codecs::jpeg::JpegDecoder::new(Cursor::new(bytes))
            .map_err(|e| Error::Decode(e.to_string()))?
            .dimensions(),
        Format::WebP => image_webp::WebPDecoder::new(Cursor::new(bytes))
            .map_err(|e| Error::Decode(e.to_string()))?
            .dimensions(),
    };
    check_size(width, height, MAX_PIXELS)?;
    Ok(Probe {
        format,
        width,
        height,
    })
}

pub fn decode(bytes: &[u8]) -> Result<Decoded, Error> {
    decode_up_to(bytes, MAX_PIXELS)
}

/// The same for a picture of so many pixels at most, for who has the memory: see [`MAX_PIXELS`].
pub fn decode_up_to(bytes: &[u8], pixels: u64) -> Result<Decoded, Error> {
    let format = sniff(bytes).ok_or(Error::Unrecognised)?;
    if is_animated(bytes) {
        return Err(Error::Unsupported(Unsupported::Animated));
    }
    match format {
        Format::Png => decode_png(bytes, pixels),
        Format::Jpeg => decode_jpeg(bytes, pixels),
        Format::WebP => decode_webp(bytes, pixels),
    }
}

fn decode_png(bytes: &[u8], pixels: u64) -> Result<Decoded, Error> {
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), limits(pixels));
    decoder.set_ignore_text_chunk(true);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder
        .read_info()
        .map_err(|e| Error::Decode(e.to_string()))?;
    let info = reader.info();
    check_size(info.width, info.height, pixels)?;
    if info.animation_control.is_some() {
        return Err(Error::Unsupported(Unsupported::Animated));
    }
    let meta = Metadata {
        icc: info.icc_profile.as_deref().map(<[u8]>::to_vec),
        exif: info.exif_metadata.as_deref().map(<[u8]>::to_vec),
        xmp: None,
        png_chunks: kept_png_chunks(bytes),
        half_colour: false,
    };
    let exact = info.bit_depth != png::BitDepth::Sixteen;
    let mut buf = vec![
        0u8;
        reader
            .output_buffer_size()
            .ok_or_else(|| Error::Decode("size overflow".into()))?
    ];
    let out = reader
        .next_frame(&mut buf)
        .map_err(|e| Error::Decode(e.to_string()))?;
    let n = (out.width * out.height) as usize;
    let rgba: Vec<u8> = match out.color_type {
        png::ColorType::Rgba => {
            // The buffer is the picture already; no second copy of the largest allocation.
            buf.truncate(n * 4);
            buf
        }
        png::ColorType::Rgb => buf[..n * 3]
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::Grayscale => buf[..n].iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf[..n * 2]
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Indexed => return Err(Error::Decode("palette not expanded".into())),
    };
    let image = Image::new(out.width, out.height, rgba)
        .ok_or_else(|| Error::Decode("size mismatch".into()))?;
    Ok(Decoded {
        format: Format::Png,
        image,
        exact,
        meta,
    })
}

fn decode_jpeg(bytes: &[u8], pixels: u64) -> Result<Decoded, Error> {
    let mut decoder = image::codecs::jpeg::JpegDecoder::new(Cursor::new(bytes))
        .map_err(|e| Error::Decode(e.to_string()))?;
    let (width, height) = decoder.dimensions();
    check_size(width, height, pixels)?;
    // The pixels stay as stored and the EXIF goes out as it came in, orientation included, so the output is turned
    // by a viewer exactly as the input was. (Turning the pixels and keeping the tag would turn it twice.)
    let meta = Metadata {
        icc: decoder
            .icc_profile()
            .map_err(|e| Error::Decode(e.to_string()))?,
        exif: decoder
            .exif_metadata()
            .map_err(|e| Error::Decode(e.to_string()))?,
        half_colour: crate::jpeg::has_half_colour(bytes),
        ..Metadata::default()
    };
    let dynamic =
        image::DynamicImage::from_decoder(decoder).map_err(|e| Error::Decode(e.to_string()))?;
    let rgba = dynamic.into_rgba8();
    let (width, height) = rgba.dimensions();
    let image = Image::new(width, height, rgba.into_raw())
        .ok_or_else(|| Error::Decode("size mismatch".into()))?;
    Ok(Decoded {
        format: Format::Jpeg,
        image,
        exact: false,
        meta,
    })
}

fn decode_webp(bytes: &[u8], pixels: u64) -> Result<Decoded, Error> {
    let mut decoder = image_webp::WebPDecoder::new(Cursor::new(bytes))
        .map_err(|e| Error::Decode(e.to_string()))?;
    let (width, height) = decoder.dimensions();
    check_size(width, height, pixels)?;
    if decoder.is_animated() {
        return Err(Error::Unsupported(Unsupported::Animated));
    }
    let meta = Metadata {
        icc: decoder
            .icc_profile()
            .map_err(|e| Error::Decode(e.to_string()))?,
        exif: decoder
            .exif_metadata()
            .map_err(|e| Error::Decode(e.to_string()))?,
        xmp: decoder
            .xmp_metadata()
            .map_err(|e| Error::Decode(e.to_string()))?,
        ..Metadata::default()
    };
    let mut buf = vec![
        0u8;
        decoder
            .output_buffer_size()
            .ok_or_else(|| Error::Decode("size overflow".into()))?
    ];
    decoder
        .read_image(&mut buf)
        .map_err(|e| Error::Decode(e.to_string()))?;
    let rgba = if decoder.has_alpha() {
        buf
    } else {
        buf.as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect()
    };
    let image =
        Image::new(width, height, rgba).ok_or_else(|| Error::Decode("size mismatch".into()))?;
    // A lossy WebP's pixels are a decoder's output too, but re-encoding them losslessly keeps them as they are.
    Ok(Decoded {
        format: Format::WebP,
        image,
        exact: true,
        meta,
    })
}

#[cfg(test)]
pub(crate) mod fixtures {
    //! Files with metadata in them, for the tests here and in the encoders.

    use super::*;

    /// A TIFF-header EXIF block with one IFD entry: tag 0x0112 Orientation, SHORT, count 1, value `orientation`.
    pub fn exif_with_orientation(orientation: u16) -> Vec<u8> {
        let mut t = vec![b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0];
        t.extend_from_slice(&[0x12, 0x01, 3, 0, 1, 0, 0, 0]);
        t.extend_from_slice(&orientation.to_le_bytes());
        t.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        t
    }

    /// Not a usable profile, but a header with the colour space `space` where a profile has it (bytes 16 to 19),
    /// and bytes a decoder hands back unchanged.
    pub fn icc_for(space: &[u8; 4]) -> Vec<u8> {
        let mut p = vec![0u8; 128];
        p[12..16].copy_from_slice(b"mntr");
        p[16..20].copy_from_slice(space);
        p[20..24].copy_from_slice(b"XYZ ");
        p[36..40].copy_from_slice(b"acsp");
        p.extend((0..300u32).map(|i| (i * 7 % 256) as u8));
        let len = p.len() as u32;
        p[..4].copy_from_slice(&len.to_be_bytes());
        p
    }

    /// An RGB profile.
    pub fn fake_icc() -> Vec<u8> {
        icc_for(b"RGB ")
    }

    /// A chunk as a PNG stores it: length, type, data, CRC-32.
    pub fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in kind.iter().chain(data) {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
            }
        }
        let mut out = (data.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        out.extend_from_slice(&(!crc).to_be_bytes());
        out
    }

    /// `png` with `chunks` put in right after its `IHDR`.
    pub fn with_chunks_after_ihdr(png: &[u8], chunks: &[Vec<u8>]) -> Vec<u8> {
        let mut out = png[..33].to_vec();
        for c in chunks {
            out.extend_from_slice(c);
        }
        out.extend_from_slice(&png[33..]);
        out
    }

    /// A 4x2 JPEG, left half red, right half blue, with an APP1 EXIF saying `orientation` and an APP2 ICC profile.
    pub fn jpeg_with_exif_and_icc(orientation: u16) -> Vec<u8> {
        let mut rgb = Vec::new();
        for _ in 0..2 {
            rgb.extend_from_slice(&[255, 0, 0, 255, 0, 0, 0, 0, 255, 0, 0, 255]);
        }
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 100)
            .encode(&rgb, 4, 2, image::ExtendedColorType::Rgb8)
            .unwrap();
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend_from_slice(&exif_with_orientation(orientation));
        let mut app2 = b"ICC_PROFILE\0\x01\x01".to_vec();
        app2.extend_from_slice(&fake_icc());
        let mut out = jpeg[..2].to_vec();
        for (marker, body) in [(0xE1u8, &app1), (0xE2, &app2)] {
            out.extend_from_slice(&[0xFF, marker]);
            out.extend_from_slice(&((body.len() + 2) as u16).to_be_bytes());
            out.extend_from_slice(body);
        }
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    /// `img` as an RGBA PNG (grey and grey-alpha when `img` is grey and the profile is `GRAY`) with a gamma of
    /// 1/1.8, other primaries than sRGB's, an EXIF block and either an ICC profile for `space` or, with `space`
    /// `None`, an `sRGB` chunk next to that gamma and a `cICP` chunk: what the `png` crate's encoder would not
    /// write back by itself.
    pub fn png_with_colour_chunks(img: &Image, space: Option<&[u8; 4]>) -> Vec<u8> {
        let mut out = Vec::new();
        let grey = space == Some(b"GRAY");
        let mut info = png::Info::with_size(img.width, img.height);
        info.bit_depth = png::BitDepth::Eight;
        let data: Vec<u8> = if grey {
            info.color_type = png::ColorType::GrayscaleAlpha;
            img.pixels().flat_map(|p| [p[0], p[3]]).collect()
        } else {
            info.color_type = png::ColorType::Rgba;
            img.rgba.clone()
        };
        if let Some(space) = space {
            info.icc_profile = Some(icc_for(space).into());
        }
        let mut e = png::Encoder::with_info(&mut out, info).unwrap();
        // The fastest level, so there is something for `compress` to shrink.
        e.set_compression(png::Compression::Fastest);
        e.write_header().unwrap().write_image_data(&data).unwrap();
        let mut chunks = vec![
            png_chunk(b"gAMA", &55_556u32.to_be_bytes()),
            png_chunk(
                b"cHRM",
                &[
                    0u8, 0, 122, 47, 0, 0, 128, 132, 0, 0, 250, 0, 0, 0, 128, 232, 0, 0, 117, 48,
                    0, 0, 234, 96, 0, 0, 58, 152, 0, 0, 23, 112,
                ],
            ),
        ];
        if space.is_none() {
            chunks.push(png_chunk(b"sRGB", &[0]));
            chunks.push(png_chunk(b"cICP", &[1, 13, 0, 1]));
        }
        chunks.push(png_chunk(b"eXIf", &exif_with_orientation(6)));
        with_chunks_after_ihdr(&out, &chunks)
    }

    /// Two frames of 64×32 as an APNG (`acTL`, then `fcTL` and data for each frame), as small as the one that was
    /// uploaded and taken back as a still.
    pub fn apng() -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, 64, 32);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.set_animated(2, 0).unwrap();
        let mut w = e.write_header().unwrap();
        w.write_image_data(&[255u8; 64 * 32 * 4]).unwrap();
        w.write_image_data(&[0u8; 64 * 32 * 4]).unwrap();
        w.finish().unwrap();
        out
    }

    /// A WebP of `chunks` after the RIFF header, the RIFF length right.
    pub fn webp_of_chunks(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut body = b"WEBP".to_vec();
        for (kind, data) in chunks {
            body.extend_from_slice(*kind);
            body.extend_from_slice(&(data.len() as u32).to_le_bytes());
            body.extend_from_slice(data);
            if data.len() % 2 == 1 {
                body.push(0);
            }
        }
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&body);
        out
    }

    /// `img` as a lossless WebP with ICCP, EXIF and XMP chunks.
    pub fn webp_with_metadata(img: &Image) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = image_webp::WebPEncoder::new(&mut out);
        e.set_icc_profile(fake_icc());
        e.set_exif_metadata(exif_with_orientation(8));
        e.set_xmp_metadata(b"<x:xmpmeta/>".to_vec());
        e.encode(
            &img.rgba,
            img.width,
            img.height,
            image_webp::ColorType::Rgba8,
        )
        .unwrap();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;
    use crate::testing::*;

    #[test]
    fn who_calls_says_how_many_pixels_are_taken() {
        let file = png_of(&gradient(10, 5, false));
        assert!(decode_up_to(&file, 50).is_ok());
        let (width, height) = (10, 5);
        let large = Err(Error::TooLarge { width, height });
        assert_eq!(decode_up_to(&file, 49).map(|_| ()), large);
    }

    #[test]
    fn the_signature_decides_not_the_name() {
        assert_eq!(
            sniff(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0]),
            Some(Format::Png)
        );
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0]), Some(Format::Jpeg));
        assert_eq!(sniff(b"RIFF\x00\x00\x00\x00WEBPVP8 "), Some(Format::WebP));
        assert_eq!(sniff(b"RIFF\x00\x00\x00\x00WAVE"), None);
        assert_eq!(sniff(b""), None);
        assert_eq!(sniff(b"GIF89a"), None);
    }

    /// Regression: the decoder used to turn the pixels by the EXIF orientation and the encoder dropped the EXIF.
    #[test]
    fn a_jpeg_keeps_its_stored_orientation_and_its_metadata_is_read() {
        let d = decode(&jpeg_with_exif_and_icc(6)).unwrap();
        assert_eq!(
            (d.image.width, d.image.height),
            (4, 2),
            "as stored, not turned"
        );
        let left = &d.image.rgba[..4];
        assert!(
            left[0] > 200 && left[2] < 60,
            "red stays on the left: {left:?}"
        );
        assert_eq!(d.meta.exif.as_deref(), Some(&exif_with_orientation(6)[..]));
        assert_eq!(d.meta.icc.as_deref(), Some(&fake_icc()[..]));
        assert!(!d.exact);
    }

    #[test]
    fn png_colour_chunks_are_kept_whole() {
        let img = gradient(20, 10, true);
        let input = png_with_colour_chunks(&img, Some(b"RGB "));
        let d = decode(&input).unwrap();
        assert_eq!(d.image, img);
        assert_eq!(d.meta.icc.as_deref(), Some(&fake_icc()[..]));
        assert_eq!(d.meta.exif.as_deref(), Some(&exif_with_orientation(6)[..]));
        let kinds = |chunks: &[u8]| {
            let mut out = Vec::new();
            let mut at = 0;
            while at < chunks.len() {
                let len = u32::from_be_bytes(chunks[at..at + 4].try_into().unwrap()) as usize;
                out.push(String::from_utf8(chunks[at + 4..at + 8].to_vec()).unwrap());
                at += 12 + len;
            }
            out
        };
        assert_eq!(
            kinds(&d.meta.png_chunks),
            ["gAMA", "cHRM", "eXIf", "iCCP"],
            "in file order"
        );
        let gama = png_chunk(b"gAMA", &55_556u32.to_be_bytes());
        assert!(
            d.meta.png_chunks.windows(gama.len()).any(|w| w == gama),
            "byte for byte, CRC included"
        );
        let d = decode(&png_with_colour_chunks(&img, None)).unwrap();
        assert_eq!(
            kinds(&d.meta.png_chunks),
            ["gAMA", "cHRM", "sRGB", "cICP", "eXIf"]
        );
        assert_eq!(
            decode(&png_of(&img)).unwrap().meta,
            Metadata::default(),
            "a plain PNG has none"
        );
    }

    #[test]
    fn the_profile_s_colour_space_decides_the_channels() {
        let with = |space: &[u8; 4]| Metadata {
            icc: Some(icc_for(space)),
            ..Metadata::default()
        };
        assert_eq!(Metadata::default().channels(), Ok(Channels::Any));
        assert_eq!(with(b"RGB ").channels(), Ok(Channels::Colour));
        assert_eq!(with(b"GRAY").channels(), Ok(Channels::Grey));
        assert_eq!(
            with(b"CMYK").channels(),
            Err(Error::Unsupported(Unsupported::ColourMetadata))
        );
        assert_eq!(
            Metadata {
                icc: Some(vec![1, 2, 3]),
                ..Metadata::default()
            }
            .channels(),
            Err(Error::Unsupported(Unsupported::ColourMetadata)),
            "too short to say"
        );
    }

    #[test]
    fn webp_metadata_is_read() {
        let img = gradient(20, 10, true);
        let d = decode(&webp_with_metadata(&img)).unwrap();
        assert_eq!(d.image, img);
        assert_eq!(d.meta.icc.as_deref(), Some(&fake_icc()[..]));
        assert_eq!(d.meta.exif.as_deref(), Some(&exif_with_orientation(8)[..]));
        assert_eq!(d.meta.xmp.as_deref(), Some(&b"<x:xmpmeta/>"[..]));
    }

    /// Regression: a two-frame APNG passed the probe, was uploaded, and a still PNG of its size came back and was
    /// kept. Animations are refused by the probe and by the decoder, PNG and WebP, however they say it.
    #[test]
    fn animations_are_refused_before_anything_is_done_with_them() {
        let animated = Err(Error::Unsupported(Unsupported::Animated));
        let apng = apng();
        assert!(apng.len() < 400, "{}", apng.len());
        assert!(is_animated(&apng));
        assert_eq!(probe(&apng).map(|_| ()), animated);
        assert_eq!(decode(&apng).map(|_| ()), animated);
        let still = png_of(&gradient(64, 32, true));
        assert!(!is_animated(&still) && probe(&still).is_ok());
        // `acTL` belongs before the image data; one anywhere is still a claim to be an animation.
        let late = {
            let iend = still.len() - 12;
            let mut v = still[..iend].to_vec();
            v.extend_from_slice(&png_chunk(b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]));
            v.extend_from_slice(&still[iend..]);
            v
        };
        assert!(is_animated(&late));
        // WebP: the VP8X animation flag (bit 1 of its first byte), or an ANIM or ANMF chunk without it.
        let vp8x = |flags: u8| [flags, 0, 0, 0, 63, 0, 0, 31, 0, 0];
        let flagged = webp_of_chunks(&[(b"VP8X", &vp8x(0x02)), (b"ANIM", &[0; 6])]);
        assert!(is_animated(&flagged));
        assert_eq!(probe(&flagged).map(|_| ()), animated);
        assert_eq!(decode(&flagged).map(|_| ()), animated);
        let unflagged = webp_of_chunks(&[
            (b"VP8X", &vp8x(0)),
            (b"ICCP", &[1, 2, 3]),
            (b"ANMF", &[0; 16]),
        ]);
        assert!(
            is_animated(&unflagged),
            "an odd-sized chunk before it, padded"
        );
        assert_eq!(probe(&unflagged).map(|_| ()), animated);
        let anim_only = webp_of_chunks(&[(b"ANIM", &[0; 6])]);
        assert!(is_animated(&anim_only));
        let img = gradient(20, 10, true);
        assert!(
            !is_animated(&webp_with_metadata(&img)),
            "VP8X with metadata flags only"
        );
        assert!(probe(&webp_with_metadata(&img)).is_ok());
        assert!(!is_animated(&jpeg_with_exif_and_icc(1)));
        assert!(
            !is_animated(b"RIFF\xff\xff\xff\xffWEBPANI"),
            "cut off: not an animation by what is there"
        );
    }

    #[test]
    fn the_probe_reads_the_header_only() {
        let img = gradient(30, 20, false);
        assert_eq!(
            probe(&png_of(&img)).unwrap(),
            Probe {
                format: Format::Png,
                width: 30,
                height: 20
            }
        );
        assert_eq!(
            probe(&jpeg_with_exif_and_icc(6)).unwrap(),
            Probe {
                format: Format::Jpeg,
                width: 4,
                height: 2
            }
        );
        assert_eq!(
            probe(&webp_with_metadata(&img)).unwrap(),
            Probe {
                format: Format::WebP,
                width: 30,
                height: 20
            }
        );
        assert_eq!(probe(b"hello"), Err(Error::Unrecognised));
        let png = png_of(&img);
        // The header is whole and the data has begun, but not ended: the probe answers, the decoder does not.
        let idat = png.windows(4).position(|w| w == b"IDAT").unwrap();
        assert!(probe(&png[..idat + 8]).is_ok());
        assert!(decode(&png[..idat + 8]).is_err());
    }
}

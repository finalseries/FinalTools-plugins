//! TinyImg's compression core: bytes of a PNG, JPEG or WebP in, smaller bytes of the same format out. No file, no
//! network, no thread: the plug-in around it does the talking with FinalTools, and this crate is tested natively and
//! built for `wasm32-unknown-unknown` unchanged.
//!
//! - [`sniff`] tells the format from the first bytes; the file's extension is never trusted.
//! - [`decode`] turns any of the three into 8-bit RGBA pixels ([`Image`]).
//! - [`compress`] does the whole job under [`Options`]: for a PNG, a lossless rewrite (fewer channels, a palette
//!   where 256 colours suffice, the best filter, deflate at its highest level, every ancillary chunk dropped) or, in
//!   lossy mode, a dithered 256-colour palette; for a JPEG, a re-encode at the chosen quality; for a WebP, a lossless
//!   re-encode. The output is kept only when it is smaller than the input ([`Outcome::AlreadySmall`] otherwise).
//!
//! Every encoder here is pure Rust from crates.io under a licence in the repository's `deny.toml`.

#![forbid(unsafe_code)]

mod decode;
mod jpeg;
mod png_codec;
mod quant;
mod webp;

use std::fmt;

pub use decode::{decode, sniff, Decoded};
pub use quant::{quantize, Quantized};
#[doc(hidden)]
pub use png_codec::candidates as png_candidates;

/// A quantized picture as a palette PNG, for callers that quantize themselves.
pub fn encode_palette(q: &Quantized, effort: Effort) -> Vec<u8> {
    png_codec::encode_indexed(q, effort)
}

/// Pixels an image may have at most (about 8,000 by 5,000); above it [`Error::TooLarge`], before any pixel is
/// allocated. Four bytes a pixel, this is 160 MiB of RGBA, which fits the sandbox's memory with room to work.
pub const MAX_PIXELS: u64 = 40_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Png,
    Jpeg,
    WebP,
}

impl Format {
    /// The extension written in lower case, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpg",
            Format::WebP => "webp",
        }
    }

    /// The MIME type the Tinify service names the format by, and that a browser would.
    pub fn mime(self) -> &'static str {
        match self {
            Format::Png => "image/png",
            Format::Jpeg => "image/jpeg",
            Format::WebP => "image/webp",
        }
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Format::Png => "PNG",
            Format::Jpeg => "JPEG",
            Format::WebP => "WebP",
        })
    }
}

/// Decoded pixels: 8 bits a channel, red, green, blue, alpha, rows top to bottom, no padding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    /// `rgba` must hold `width * height * 4` bytes.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Image> {
        let n = u64::from(width) * u64::from(height) * 4;
        (n == rgba.len() as u64 && width > 0 && height > 0).then_some(Image { width, height, rgba })
    }

    pub fn pixels(&self) -> impl Iterator<Item = [u8; 4]> + '_ {
        self.rgba.as_chunks::<4>().0.iter().copied()
    }

    /// Every alpha is 255.
    pub fn is_opaque(&self) -> bool {
        self.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
    }

    /// Every pixel has red equal to green equal to blue.
    pub fn is_grey(&self) -> bool {
        self.rgba.as_chunks::<4>().0.iter().all(|p| p[0] == p[1] && p[1] == p[2])
    }

    /// The distinct colours, in first-seen order, or `None` once there are more than `limit`.
    pub fn colours(&self, limit: usize) -> Option<Vec<[u8; 4]>> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for p in self.pixels() {
            // A fully transparent pixel is one colour whatever its hidden red, green and blue.
            let p = if p[3] == 0 { [0, 0, 0, 0] } else { p };
            if seen.insert(p) {
                out.push(p);
                if out.len() > limit {
                    return None;
                }
            }
        }
        Some(out)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Pixels come out exactly as they went in (a JPEG cannot, and is left alone).
    Lossless,
    /// A PNG with more than 256 colours gets a dithered palette; a JPEG is re-encoded at `quality`.
    #[default]
    Lossy,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Effort {
    /// Deflate at its highest level; a second or two for a large picture.
    #[default]
    Normal,
    /// Zopfli on the PNG as well: several times slower, a few percent smaller.
    Smallest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub mode: Mode,
    /// JPEG quality, 1 to 100; clamped. Nothing else reads it.
    pub quality: u8,
    pub effort: Effort,
}

impl Default for Options {
    fn default() -> Self {
        Options { mode: Mode::Lossy, quality: DEFAULT_QUALITY, effort: Effort::Normal }
    }
}

/// The JPEG quality when none is chosen: visibly the same as a camera's output at a fraction of the size.
pub const DEFAULT_QUALITY: u8 = 80;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Bytes of the same format, smaller than the input.
    Shrunk {
        format: Format,
        bytes: Vec<u8>,
        /// Whether the pixels are exactly the input's.
        lossless: bool,
    },
    /// Nothing this crate can do makes the file smaller; the input is the output.
    AlreadySmall { format: Format },
}

impl Outcome {
    pub fn format(&self) -> Format {
        match self {
            Outcome::Shrunk { format, .. } | Outcome::AlreadySmall { format } => *format,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not a PNG, JPEG or WebP by its first bytes.
    Unrecognised,
    /// A kind of the format this crate does not handle.
    Unsupported(Unsupported),
    /// More than [`MAX_PIXELS`].
    TooLarge { width: u32, height: u32 },
    /// The file is damaged or truncated.
    Decode(String),
    Encode(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsupported {
    /// An animated PNG or WebP: only the first frame would survive.
    Animated,
    /// A 16-bit PNG in lossless mode: the pixels are reduced to 8 bits on the way in.
    SixteenBitLossless,
}

impl fmt::Display for Unsupported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Unsupported::Animated => "an animated picture",
            Unsupported::SixteenBitLossless => "a 16-bit PNG in lossless mode",
        })
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Unrecognised => write!(f, "not a PNG, JPEG or WebP"),
            Error::Unsupported(what) => write!(f, "unsupported: {what}"),
            Error::TooLarge { width, height } => write!(f, "{width}x{height} is more than {MAX_PIXELS} pixels"),
            Error::Decode(why) => write!(f, "cannot decode: {why}"),
            Error::Encode(why) => write!(f, "cannot encode: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// The whole job: sniff, decode, encode under `options`, keep the smaller of input and output.
pub fn compress(input: &[u8], options: &Options) -> Result<Outcome, Error> {
    let decoded = decode(input)?;
    let format = decoded.format;
    let (bytes, lossless) = match format {
        Format::Png => {
            if options.mode == Mode::Lossless && !decoded.exact {
                return Err(Error::Unsupported(Unsupported::SixteenBitLossless));
            }
            let lossy = options.mode == Mode::Lossy && decoded.image.colours(256).is_none();
            if lossy {
                let q = quantize(&decoded.image, quant::DEFAULT_DITHER);
                (png_codec::encode_indexed(&q, options.effort), false)
            } else {
                (png_codec::encode_lossless(&decoded.image, options.effort), decoded.exact)
            }
        }
        Format::Jpeg => {
            if options.mode == Mode::Lossless {
                return Ok(Outcome::AlreadySmall { format });
            }
            (jpeg::encode(&decoded.image, options.quality)?, false)
        }
        Format::WebP => (webp::encode(&decoded.image)?, decoded.exact),
    };
    if bytes.len() < input.len() {
        Ok(Outcome::Shrunk { format, bytes, lossless })
    } else {
        Ok(Outcome::AlreadySmall { format })
    }
}

/// `1.2 MB`, `340 KB`, `12 B`.
pub fn size_text(size: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    if size >= MB {
        format!("{:.1} MB", size as f64 / MB as f64)
    } else if size >= KB {
        format!("{} KB", size / KB)
    } else {
        format!("{size} B")
    }
}

#[cfg(test)]
pub(crate) mod testing {
    //! Pictures made in memory for the tests, and the measures the tests judge by.

    use super::Image;

    /// A smooth colour gradient, with a smooth alpha ramp when asked: far more than 256 colours.
    pub fn gradient(width: u32, height: u32, alpha: bool) -> Image {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                let r = (x * 255 / width.max(1)) as u8;
                let g = (y * 255 / height.max(1)) as u8;
                let b = ((x + y) * 255 / (width + height).max(1)) as u8;
                let a = if alpha { (255 - (x + y) * 255 / (width + height).max(1)) as u8 } else { 255 };
                rgba.extend_from_slice(&[r, g, b, a]);
            }
        }
        Image::new(width, height, rgba).unwrap()
    }

    /// Flat shapes in a handful of colours, like an interface screenshot.
    pub fn flat(width: u32, height: u32, colours: &[[u8; 4]]) -> Image {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                let i = ((x / 7) + (y / 5)) as usize % colours.len();
                rgba.extend_from_slice(&colours[i]);
            }
        }
        Image::new(width, height, rgba).unwrap()
    }

    pub fn grey(width: u32, height: u32) -> Image {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                let v = ((x * 13 + y * 29) % 256) as u8;
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
        }
        Image::new(width, height, rgba).unwrap()
    }

    /// Peak signal-to-noise ratio over all four channels, in decibels; 99 for identical pictures.
    pub fn psnr(a: &Image, b: &Image) -> f64 {
        assert_eq!((a.width, a.height), (b.width, b.height));
        let mse: f64 = a.rgba.iter().zip(&b.rgba).map(|(&x, &y)| (f64::from(x) - f64::from(y)).powi(2)).sum::<f64>() / a.rgba.len() as f64;
        if mse == 0.0 {
            99.0
        } else {
            10.0 * (255.0f64 * 255.0 / mse).log10()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    fn png_of(img: &Image) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, img.width, img.height);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.set_compression(png::Compression::Fast);
        e.write_header().unwrap().write_image_data(&img.rgba).unwrap();
        out
    }

    #[test]
    fn a_lossless_png_rewrite_keeps_every_pixel_and_is_smaller() {
        for img in [gradient(120, 80, true), gradient(120, 80, false), flat(100, 60, &[[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 128]]), grey(90, 70)] {
            let input = png_of(&img);
            let out = compress(&input, &Options { mode: Mode::Lossless, ..Options::default() }).unwrap();
            let Outcome::Shrunk { format, bytes, lossless } = out else { panic!("{out:?}") };
            assert_eq!(format, Format::Png);
            assert!(lossless);
            assert!(bytes.len() < input.len(), "{} < {}", bytes.len(), input.len());
            let back = decode(&bytes).unwrap();
            assert_eq!(back.image, img);
        }
    }

    #[test]
    fn a_lossy_png_keeps_the_size_decodes_and_stays_close() {
        let img = gradient(160, 120, true);
        let input = png_of(&img);
        let out = compress(&input, &Options::default()).unwrap();
        let Outcome::Shrunk { bytes, lossless, .. } = out else { panic!("{out:?}") };
        assert!(!lossless);
        let back = decode(&bytes).unwrap();
        assert_eq!((back.image.width, back.image.height), (160, 120));
        assert!(psnr(&img, &back.image) > 30.0, "{}", psnr(&img, &back.image));
        assert!(back.image.colours(256).is_some(), "a palette image");
    }

    #[test]
    fn a_png_with_few_colours_is_rewritten_losslessly_even_in_lossy_mode() {
        let img = flat(64, 64, &[[10, 20, 30, 255], [200, 100, 0, 255]]);
        let out = compress(&png_of(&img), &Options::default()).unwrap();
        let Outcome::Shrunk { bytes, lossless, .. } = out else { panic!("{out:?}") };
        assert!(lossless);
        assert_eq!(decode(&bytes).unwrap().image, img);
    }

    #[test]
    fn the_smallest_effort_is_never_larger_than_normal() {
        let img = gradient(100, 100, false);
        let input = png_of(&img);
        let normal = compress(&input, &Options { mode: Mode::Lossless, ..Options::default() }).unwrap();
        let smallest = compress(&input, &Options { mode: Mode::Lossless, effort: Effort::Smallest, quality: 80 }).unwrap();
        let (Outcome::Shrunk { bytes: a, .. }, Outcome::Shrunk { bytes: b, .. }) = (normal, smallest) else { panic!() };
        assert!(b.len() <= a.len(), "{} <= {}", b.len(), a.len());
        assert_eq!(decode(&b).unwrap().image, img);
    }

    #[test]
    fn a_jpeg_is_re_encoded_at_the_quality_asked_and_left_alone_in_lossless_mode() {
        let img = gradient(160, 120, false);
        let mut input = Vec::new();
        let rgb: Vec<u8> = img.rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut input, 97).encode(&rgb, 160, 120, image::ExtendedColorType::Rgb8).unwrap();
        let out = compress(&input, &Options { quality: 70, ..Options::default() }).unwrap();
        let Outcome::Shrunk { format, bytes, lossless } = out else { panic!("{out:?}") };
        assert_eq!(format, Format::Jpeg);
        assert!(!lossless);
        let back = decode(&bytes).unwrap();
        assert_eq!((back.image.width, back.image.height), (160, 120));
        assert!(psnr(&img, &back.image) > 28.0, "{}", psnr(&img, &back.image));
        assert_eq!(compress(&input, &Options { mode: Mode::Lossless, ..Options::default() }).unwrap(), Outcome::AlreadySmall { format: Format::Jpeg });
        let better = compress(&input, &Options { quality: 90, ..Options::default() }).unwrap();
        let Outcome::Shrunk { bytes: b90, .. } = better else { panic!() };
        assert!(b90.len() > bytes.len(), "quality 90 is larger than 70");
    }

    #[test]
    fn a_webp_is_re_encoded_losslessly() {
        let img = flat(80, 60, &[[1, 2, 3, 255], [4, 5, 6, 255], [7, 8, 9, 255], [250, 250, 250, 255]]);
        let mut input = Vec::new();
        image_webp::WebPEncoder::new(&mut input).encode(&img.rgba, 80, 60, image_webp::ColorType::Rgba8).unwrap();
        let out = compress(&input, &Options::default()).unwrap();
        match out {
            Outcome::Shrunk { format, bytes, lossless } => {
                assert_eq!(format, Format::WebP);
                assert!(lossless);
                assert_eq!(decode(&bytes).unwrap().image, img);
            }
            Outcome::AlreadySmall { format } => assert_eq!(format, Format::WebP),
        }
    }

    #[test]
    fn what_cannot_shrink_is_reported_not_grown() {
        let img = flat(16, 16, &[[0, 0, 0, 255]]);
        let tiny = compress(&png_of(&img), &Options::default()).unwrap();
        let once = match tiny {
            Outcome::Shrunk { bytes, .. } => bytes,
            Outcome::AlreadySmall { .. } => return,
        };
        assert_eq!(compress(&once, &Options::default()).unwrap(), Outcome::AlreadySmall { format: Format::Png }, "the output of one pass is as small as the next pass gets");
    }

    #[test]
    fn errors_name_what_went_wrong() {
        assert_eq!(compress(b"hello", &Options::default()), Err(Error::Unrecognised));
        assert!(matches!(compress(&png_of(&grey(8, 8))[..40], &Options::default()), Err(Error::Decode(_))));
        let mut big = Vec::new();
        let mut e = png::Encoder::new(&mut big, 9_000, 5_000);
        e.set_color(png::ColorType::Grayscale);
        e.set_depth(png::BitDepth::One);
        e.write_header().unwrap().write_image_data(&vec![0u8; 1125 * 5_000]).unwrap();
        assert_eq!(compress(&big, &Options::default()), Err(Error::TooLarge { width: 9_000, height: 5_000 }));
    }

    #[test]
    fn sixteen_bit_pngs_are_lossy_only() {
        let mut input = Vec::new();
        let mut e = png::Encoder::new(&mut input, 4, 4);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Sixteen);
        let data: Vec<u8> = (0..4 * 4 * 6).map(|i| (i * 37 % 256) as u8).collect();
        e.write_header().unwrap().write_image_data(&data).unwrap();
        assert!(matches!(compress(&input, &Options { mode: Mode::Lossless, ..Options::default() }), Err(Error::Unsupported(_))));
        assert!(compress(&input, &Options::default()).is_ok());
    }

    #[test]
    fn sizes_read_like_a_file_manager() {
        assert_eq!(size_text(12), "12 B");
        assert_eq!(size_text(1200), "1 KB");
        assert_eq!(size_text(3 * 1024 * 1024 + 200 * 1024), "3.2 MB");
    }

    /// The five pictures in `testdata/` round-trip: a PNG and a WebP lossless, every one decodable, the size kept.
    #[test]
    fn the_test_pictures_compress() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
        for name in ["photo.jpg", "screenshot.png", "icon.png", "gradient.png", "photo.webp"] {
            let input = std::fs::read(dir.join(name)).unwrap();
            let original = decode(&input).unwrap();
            for mode in [Mode::Lossless, Mode::Lossy] {
                let out = compress(&input, &Options { mode, ..Options::default() }).unwrap();
                if let Outcome::Shrunk { bytes, lossless, format } = out {
                    assert_eq!(format, original.format);
                    let back = decode(&bytes).unwrap();
                    assert_eq!((back.image.width, back.image.height), (original.image.width, original.image.height), "{name}");
                    if lossless {
                        assert_eq!(back.image, original.image, "{name} {mode:?}");
                    } else {
                        assert!(psnr(&original.image, &back.image) > 30.0, "{name} {mode:?}: {}", psnr(&original.image, &back.image));
                    }
                }
            }
        }
    }
}

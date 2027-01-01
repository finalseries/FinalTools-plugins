//! TinyImg's compression core: bytes of a PNG, JPEG or WebP in, smaller bytes of the same format out. No file, no
//! network, no thread: the plug-in around it does the talking with FinalTools.
//!
//! - [`sniff`] tells the format from the first bytes; the file's extension is never trusted. [`probe`] reads the
//!   header only: format, width and height, without a pixel decoded.
//! - [`decode`] turns any of the three into 8-bit RGBA pixels ([`Image`]) and keeps the metadata that changes how
//!   the pixels are to be shown ([`Metadata`]: the ICC profile, a PNG's colour chunks, EXIF with its orientation).
//! - [`check_complete`] says whether a file is whole by its own structure (a CRC, an end marker, a length), for a
//!   file that came over the network, where the lenient decoders would fill in what a cut-off transfer lacks.
//! - [`compress`] does the whole job under [`Options`]: for a PNG, a lossless rewrite (fewer channels, a palette
//!   where 256 colours suffice, the best filter, deflate at its highest level) or, in lossy mode, a dithered
//!   256-colour palette; for a JPEG, a re-encode at the chosen quality; for a WebP, a lossless re-encode. The
//!   metadata goes into the output as it was; the output is kept only when it is smaller than the input
//!   ([`Outcome::AlreadySmall`] otherwise).
//!
//! Lossless means every pixel's four channels come back as they went in, the red, green and blue under a fully
//! transparent pixel included. Only lossy mode is allowed to touch them.
//!
//! Every encoder here is pure Rust from crates.io under a licence in the repository's `deny.toml`.

#![forbid(unsafe_code)]

mod complete;
mod decode;
mod jpeg;
mod png_codec;
mod quant;
mod resize;
mod view;
mod webp;

use std::fmt;

pub use complete::{check_complete, decode_complete};
pub use decode::{decode, decode_up_to, probe, sniff, Decoded, Metadata, Probe};
#[doc(hidden)]
pub use png_codec::candidates as png_candidates;
pub use quant::{quantize, Quantized};
pub use view::compare;

/// A quantized picture as a palette PNG, for callers that quantize themselves. `meta` goes in as it is.
pub use png_codec::encode_indexed as encode_palette;

/// Pixels an image may have at most (about 5,500 by 3,600); above it [`Error::TooLarge`], before any pixel is
/// allocated. Four bytes a pixel is 80 MiB of RGBA; the encoders hold about three times that at their peak, and the
/// input file is in memory too.
pub const MAX_PIXELS: u64 = 20_000_000;

/// The width and the height may each be at most this, whatever the pixel count: the quantizer's and the filters'
/// row buffers are sized by the width.
pub const MAX_SIDE: u32 = 16_384;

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
        (n == rgba.len() as u64 && width > 0 && height > 0).then_some(Image {
            width,
            height,
            rgba,
        })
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
        self.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[0] == p[1] && p[1] == p[2])
    }

    /// The distinct colours, exactly as stored (two transparent pixels with different hidden colours are two
    /// colours), in first-seen order, or `None` once there are more than `limit`.
    pub fn colours(&self, limit: usize) -> Option<Vec<[u8; 4]>> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        let mut previous = None;
        for p in self.pixels() {
            // Flat areas only need one hash lookup per run of identical RGBA pixels.
            if previous == Some(p) {
                continue;
            }
            previous = Some(p);
            if seen.insert(p) {
                out.push(p);
                if out.len() > limit {
                    return None;
                }
            }
        }
        Some(out)
    }

    /// Red, green and blue under every fully transparent pixel set to zero: invisible, and one colour instead of
    /// many compresses better. Returns whether any pixel changed. A lossy step; never done in lossless mode.
    pub fn clear_transparent(&mut self) -> bool {
        let mut changed = false;
        for p in self.rgba.as_chunks_mut::<4>().0 {
            if p[3] == 0 && (p[0] | p[1] | p[2]) != 0 {
                *p = [0, 0, 0, 0];
                changed = true;
            }
        }
        changed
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub mode: Mode,
    /// JPEG quality, 1 to 100; clamped. Nothing else reads it.
    pub quality: u8,
    /// Store a lossy JPEG's colour at half the size each way, also when the original has it whole.
    pub half_colour: bool,
    /// Colours of a lossy PNG's palette, 2 to 256; clamped.
    pub colours: u16,
    /// The output's longer side is at most this many pixels; a smaller picture stays as it is.
    pub max_side: Option<u32>,
    /// The output is at most this many bytes, for which lossy mode gives up quality first ([`LEAST_QUALITY`]) and size
    /// in pixels then. Lossless mode does neither: what is over the limit is over it.
    pub max_bytes: Option<u64>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            mode: Mode::Lossy,
            quality: DEFAULT_QUALITY,
            half_colour: false,
            colours: MAX_COLOURS,
            max_side: None,
            max_bytes: None,
        }
    }
}

/// The JPEG quality when none is chosen: visibly the same as a camera's output at a fraction of the size.
pub const DEFAULT_QUALITY: u8 = 80;

/// The colours of a PNG palette, at most.
pub const MAX_COLOURS: u16 = 256;

/// Under this JPEG quality the blocks show; for [`Options::max_bytes`] a smaller picture looks better than a worse one.
pub const LEAST_QUALITY: u8 = 40;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Bytes of the same format, smaller than the input.
    Shrunk {
        format: Format,
        bytes: Vec<u8>,
        /// Whether the pixels are exactly the input's.
        lossless: bool,
        width: u32,
        height: u32,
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
    /// More than [`MAX_PIXELS`], or a side over [`MAX_SIDE`].
    TooLarge {
        width: u32,
        height: u32,
    },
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
    /// An ICC profile for a colour space the output's pixels are not in (CMYK, Lab, or `GRAY` on colour pixels):
    /// written back it would show the picture in other colours, and dropped too, so the file is refused instead.
    ColourMetadata,
}

impl fmt::Display for Unsupported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Unsupported::Animated => "an animated picture",
            Unsupported::SixteenBitLossless => "a 16-bit PNG in lossless mode",
            Unsupported::ColourMetadata => "an ICC profile for other pixels than RGB or grey",
        })
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Unrecognised => write!(f, "not a PNG, JPEG or WebP"),
            Error::Unsupported(what) => write!(f, "unsupported: {what}"),
            Error::TooLarge { width, height } => write!(
                f,
                "{width}x{height} is more pixels than are taken, or over {MAX_SIDE} on a side"
            ),
            Error::Decode(why) => write!(f, "cannot decode: {why}"),
            Error::Encode(why) => write!(f, "cannot encode: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// The whole job: sniff, decode, make smaller where `options` say so, encode with the metadata carried over, keep the
/// smaller of input and output.
pub fn compress(input: &[u8], options: &Options) -> Result<Outcome, Error> {
    compress_up_to(input, options, MAX_PIXELS)
}

/// The same for a picture of so many pixels at most, for who has the memory: see [`MAX_PIXELS`].
pub fn compress_up_to(input: &[u8], options: &Options, pixels: u64) -> Result<Outcome, Error> {
    let Decoded {
        format,
        mut image,
        exact,
        meta,
    } = decode_up_to(input, pixels)?;
    if format == Format::Png {
        if options.mode == Mode::Lossless && !exact {
            return Err(Error::Unsupported(Unsupported::SixteenBitLossless));
        }
        // A profile for pixels other than the ones written would show them in other colours.
        if meta.channels()? == decode::Channels::Grey && !image.is_grey() {
            return Err(Error::Unsupported(Unsupported::ColourMetadata));
        }
    }
    let mut same = exact;
    if let Some(smaller) = options.max_side.and_then(|s| resize::within(&image, s)) {
        image = smaller;
        same = false;
    } else if format == Format::Jpeg && options.mode == Mode::Lossless {
        // A re-encode is never exact.
        return Ok(Outcome::AlreadySmall { format });
    }
    // Clearing the colour under transparent pixels is a change to the pixels, so only lossy mode does it.
    if format == Format::Png && options.mode == Mode::Lossy && image.clear_transparent() {
        same = false;
    }
    let (mut bytes, lossless) = encode(&image, format, &meta, options)?;
    let mut size = (image.width, image.height);
    if let Some(limit) = options.max_bytes.filter(|_| options.mode == Mode::Lossy) {
        // An input within the limit that is not beaten stays as it is.
        if bytes.len() as u64 > limit && input.len() as u64 > limit {
            (bytes, size) = squeeze(&image, format, &meta, options, limit, bytes)?;
        }
    }
    if bytes.len() < input.len() {
        Ok(Outcome::Shrunk {
            format,
            bytes,
            lossless: lossless && same && size == (image.width, image.height),
            width: size.0,
            height: size.1,
        })
    } else {
        Ok(Outcome::AlreadySmall { format })
    }
}

/// One encoding at these settings, and whether it holds `image` exactly.
fn encode(
    image: &Image,
    format: Format,
    meta: &Metadata,
    options: &Options,
) -> Result<(Vec<u8>, bool), Error> {
    let (bytes, lossless) = match format {
        Format::Png => {
            let colours = options.colours.clamp(2, MAX_COLOURS);
            // A palette is RGB, which a GRAY profile is not for: under one, the grey layouts are all there is.
            let lossy = options.mode == Mode::Lossy
                && meta.channels()? != decode::Channels::Grey
                && image.colours(usize::from(colours)).is_none();
            if lossy {
                let q = quant::quantize_to(image, colours, quant::DEFAULT_DITHER);
                (png_codec::encode_indexed(&q, meta), false)
            } else {
                (png_codec::encode_lossless(image, meta), true)
            }
        }
        Format::Jpeg => {
            // A JPEG made smaller in lossless mode has no exact form; it gets the quality that shows no loss.
            let (quality, half_colour) = if options.mode == Mode::Lossless {
                (95, false)
            } else {
                (options.quality, options.half_colour)
            };
            (jpeg::encode(image, quality, half_colour, meta)?, false)
        }
        Format::WebP => (webp::encode(image, meta)?, true),
    };
    // The PNG encoder has no output when every filter failed.
    if bytes.is_empty() {
        return Err(Error::Encode(format!("no {format} output")));
    }
    Ok((bytes, lossless))
}

/// `image` in at most `limit` bytes, or the smallest there is when even that is over it. `first` is what the settings as
/// they are gave, over the limit. A JPEG stores its colour at half the size, and then takes the best quality that fits, down
/// to [`LEAST_QUALITY`]. What is then still over is made smaller in pixels, by as much as the bytes ask for.
fn squeeze(
    image: &Image,
    format: Format,
    meta: &Metadata,
    options: &Options,
    limit: u64,
    first: Vec<u8>,
) -> Result<(Vec<u8>, (u32, u32)), Error> {
    let whole = (image.width, image.height);
    let mut options = *options;
    let mut best = first;
    let fits = |bytes: &[u8]| bytes.len() as u64 <= limit;
    if format == Format::Jpeg && !options.half_colour && !meta.half_colour {
        // Colour goes first: in as many bytes the picture looks better with it at half the size.
        options.half_colour = true;
        let half = encode(image, format, meta, &options)?.0;
        if half.len() < best.len() {
            best = half;
        }
        if fits(&best) {
            return Ok((best, whole));
        }
    }
    if format == Format::Jpeg && options.quality > LEAST_QUALITY {
        // `low` is not known to fit until one did, `high` is known not to.
        let (mut low, mut high) = (LEAST_QUALITY, options.quality);
        options.quality = LEAST_QUALITY;
        best = encode(image, format, meta, &options)?.0;
        if fits(&best) {
            while high - low > 1 {
                options.quality = low + (high - low) / 2;
                let bytes = encode(image, format, meta, &options)?.0;
                if fits(&bytes) {
                    (low, best) = (options.quality, bytes);
                } else {
                    high = options.quality;
                }
            }
            return Ok((best, whole));
        }
    }
    // Bytes go about with the pixels, so each try is close to the one that fits; the profile and the EXIF do not shrink,
    // which the bound on the tries is for. A smaller picture may take more bytes than a larger one, where two colours
    // become many, so the smallest file is kept and not the last.
    let (mut size, mut last) = (whole, best.len());
    let mut smallest = (best, whole);
    for left in (0..=12).rev() {
        let side = size.0.max(size.1);
        if fits(&smallest.0) || side <= 1 {
            break;
        }
        let by = (limit as f64 / last as f64).sqrt().clamp(0.1, 0.99) * 0.97;
        // The last one shows whether anything fits at all.
        let side = match left {
            0 => 1,
            _ => ((f64::from(side) * by) as u32).clamp(1, side - 1),
        };
        let Some(smaller) = resize::within(image, side) else {
            break;
        };
        size = (smaller.width, smaller.height);
        let bytes = encode(&smaller, format, meta, &options)?.0;
        last = bytes.len();
        if last < smallest.0.len() {
            smallest = (bytes, size);
        }
    }
    Ok(smallest)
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
                let a = if alpha {
                    (255 - (x + y) * 255 / (width + height).max(1)) as u8
                } else {
                    255
                };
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

    /// A gradient whose top rows are fully transparent but keep a colour underneath: the test of "lossless means
    /// the hidden colour too".
    pub fn with_hidden_colour(width: u32, height: u32) -> Image {
        let mut img = gradient(width, height, false);
        for (i, p) in img
            .rgba
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
            .take(width as usize * 3)
        {
            *p = [(i % 251) as u8, 77, (i % 13) as u8, 0];
        }
        img
    }

    /// A PNG of `img` at the fastest level, so there is something to shrink.
    pub fn png_of(img: &Image) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, img.width, img.height);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.set_compression(png::Compression::Fast);
        e.write_header()
            .unwrap()
            .write_image_data(&img.rgba)
            .unwrap();
        out
    }

    /// Peak signal-to-noise ratio over all four channels, in decibels; 99 for identical pictures.
    pub fn psnr(a: &Image, b: &Image) -> f64 {
        assert_eq!((a.width, a.height), (b.width, b.height));
        let mse: f64 = a
            .rgba
            .iter()
            .zip(&b.rgba)
            .map(|(&x, &y)| (f64::from(x) - f64::from(y)).powi(2))
            .sum::<f64>()
            / a.rgba.len() as f64;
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

    #[test]
    fn colour_runs_preserve_first_seen_order_and_the_exact_limit() {
        let clear = [0, 0, 0, 0];
        let hidden = [9, 8, 7, 0];
        let alpha = [9, 8, 7, 1];
        let pixels = [clear, clear, hidden, hidden, clear, alpha, alpha, hidden];
        let image = Image::new(4, 2, pixels.concat()).unwrap();
        assert_eq!(image.colours(0), None);
        assert_eq!(image.colours(3), Some(vec![clear, hidden, alpha]));

        let palette: Vec<_> = (0..=255).rev().map(|r| [r, 0, 0, 255]).collect();
        let mut rgba: Vec<_> = palette.iter().flat_map(|&p| [p, p]).flatten().collect();
        assert_eq!(
            Image::new(512, 1, rgba.clone()).unwrap().colours(256),
            Some(palette)
        );
        rgba.extend(clear);
        assert_eq!(Image::new(513, 1, rgba).unwrap().colours(256), None);
    }

    #[test]
    fn a_png_with_no_successful_filter_is_an_encoding_error() {
        let meta = Metadata::default();
        let mut image = gradient(32, 32, true);
        // Force the PNG writer to reject every filter by omitting the final row.
        image.height += 1;
        let options = Options {
            mode: Mode::Lossless,
            ..Options::default()
        };
        assert!(matches!(
            encode(&image, Format::Png, &meta, &options),
            Err(Error::Encode(_))
        ));
    }

    #[test]
    fn a_lossless_png_rewrite_keeps_every_pixel_and_is_smaller() {
        for img in [
            gradient(120, 80, true),
            gradient(120, 80, false),
            flat(
                100,
                60,
                &[[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 128]],
            ),
            grey(90, 70),
        ] {
            let input = png_of(&img);
            let out = compress(
                &input,
                &Options {
                    mode: Mode::Lossless,
                    ..Options::default()
                },
            )
            .unwrap();
            let Outcome::Shrunk {
                format,
                bytes,
                lossless,
                ..
            } = out
            else {
                panic!("{out:?}")
            };
            assert_eq!(format, Format::Png);
            assert!(lossless);
            assert!(
                bytes.len() < input.len(),
                "{} < {}",
                bytes.len(),
                input.len()
            );
            let back = decode(&bytes).unwrap();
            assert_eq!(back.image, img);
        }
    }

    /// Regression: a PNG's colour chunks and EXIF were dropped by `compress` in both modes; a CMYK profile is
    /// refused instead of going out on RGB pixels.
    #[test]
    fn compress_keeps_a_png_s_colour_chunks_and_refuses_a_profile_for_other_pixels() {
        use decode::fixtures::*;
        for (img, space) in [
            (gradient(120, 80, true), None),
            (gradient(120, 80, false), Some(b"RGB ")),
            (grey(90, 70), Some(b"GRAY")),
        ] {
            let input = png_with_colour_chunks(&img, space);
            let before = decode(&input).unwrap().meta;
            for mode in [Mode::Lossless, Mode::Lossy] {
                let out = compress(
                    &input,
                    &Options {
                        mode,
                        ..Options::default()
                    },
                )
                .unwrap();
                let Outcome::Shrunk { bytes, .. } = out else {
                    panic!("{space:?} {mode:?}: {out:?}")
                };
                let after = decode(&bytes).unwrap();
                assert_eq!(after.meta, before, "{space:?} {mode:?}");
                if mode == Mode::Lossless {
                    assert_eq!(after.image, img);
                }
            }
        }
        let cmyk = png_with_colour_chunks(&gradient(40, 30, false), Some(b"CMYK"));
        for mode in [Mode::Lossless, Mode::Lossy] {
            assert_eq!(
                compress(
                    &cmyk,
                    &Options {
                        mode,
                        ..Options::default()
                    }
                ),
                Err(Error::Unsupported(Unsupported::ColourMetadata))
            );
        }
    }

    /// Regression: the colour under fully transparent pixels used to be zeroed on the lossless path too.
    #[test]
    fn lossless_keeps_the_colour_under_transparent_pixels() {
        for img in [with_hidden_colour(64, 48), {
            // Few colours, so the palette path: two transparent entries with different hidden colours.
            flat(
                40,
                30,
                &[[9, 9, 9, 0], [200, 1, 1, 0], [1, 2, 3, 255], [4, 5, 6, 255]],
            )
        }] {
            let input = png_of(&img);
            let out = compress(
                &input,
                &Options {
                    mode: Mode::Lossless,
                    ..Options::default()
                },
            )
            .unwrap();
            let Outcome::Shrunk {
                bytes, lossless, ..
            } = out
            else {
                panic!("{out:?}")
            };
            assert!(lossless);
            assert_eq!(
                decode(&bytes).unwrap().image.rgba,
                img.rgba,
                "every byte, hidden ones included"
            );
        }
        // Lossy mode may clear them, and says so by not calling the result lossless.
        let img = flat(
            40,
            30,
            &[[9, 9, 9, 0], [200, 1, 1, 0], [1, 2, 3, 255], [4, 5, 6, 255]],
        );
        let out = compress(&png_of(&img), &Options::default()).unwrap();
        let Outcome::Shrunk {
            bytes, lossless, ..
        } = out
        else {
            panic!("{out:?}")
        };
        assert!(!lossless);
        let back = decode(&bytes).unwrap().image;
        assert!(back.pixels().all(|p| p[3] != 0 || p == [0, 0, 0, 0]));
        assert!(
            back.pixels()
                .zip(img.pixels())
                .all(|(a, b)| a[3] == b[3] && (a[3] == 0 || a == b)),
            "visible pixels untouched"
        );
    }

    #[test]
    fn a_lossy_png_keeps_the_size_decodes_and_stays_close() {
        let img = gradient(160, 120, true);
        let input = png_of(&img);
        let out = compress(&input, &Options::default()).unwrap();
        let Outcome::Shrunk {
            bytes, lossless, ..
        } = out
        else {
            panic!("{out:?}")
        };
        assert!(!lossless);
        let back = decode(&bytes).unwrap();
        assert_eq!((back.image.width, back.image.height), (160, 120));
        assert!(
            psnr(&img, &back.image) > 30.0,
            "{}",
            psnr(&img, &back.image)
        );
        assert!(back.image.colours(256).is_some(), "a palette image");
    }

    #[test]
    fn a_png_with_few_colours_is_rewritten_losslessly_even_in_lossy_mode() {
        let img = flat(64, 64, &[[10, 20, 30, 255], [200, 100, 0, 255]]);
        let out = compress(&png_of(&img), &Options::default()).unwrap();
        let Outcome::Shrunk {
            bytes, lossless, ..
        } = out
        else {
            panic!("{out:?}")
        };
        assert!(lossless);
        assert_eq!(decode(&bytes).unwrap().image, img);
    }

    #[test]
    fn a_jpeg_is_re_encoded_at_the_quality_asked_and_left_alone_in_lossless_mode() {
        let img = gradient(160, 120, false);
        let mut input = Vec::new();
        let rgb: Vec<u8> = img
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut input, 97)
            .encode(&rgb, 160, 120, image::ExtendedColorType::Rgb8)
            .unwrap();
        let out = compress(
            &input,
            &Options {
                quality: 70,
                ..Options::default()
            },
        )
        .unwrap();
        let Outcome::Shrunk {
            format,
            bytes,
            lossless,
            ..
        } = out
        else {
            panic!("{out:?}")
        };
        assert_eq!(format, Format::Jpeg);
        assert!(!lossless);
        let back = decode(&bytes).unwrap();
        assert_eq!((back.image.width, back.image.height), (160, 120));
        assert!(
            psnr(&img, &back.image) > 28.0,
            "{}",
            psnr(&img, &back.image)
        );
        assert_eq!(
            compress(
                &input,
                &Options {
                    mode: Mode::Lossless,
                    ..Options::default()
                }
            )
            .unwrap(),
            Outcome::AlreadySmall {
                format: Format::Jpeg
            }
        );
        let better = compress(
            &input,
            &Options {
                quality: 90,
                ..Options::default()
            },
        )
        .unwrap();
        let Outcome::Shrunk { bytes: b90, .. } = better else {
            panic!()
        };
        assert!(b90.len() > bytes.len(), "quality 90 is larger than 70");
    }

    #[test]
    fn a_webp_is_re_encoded_losslessly() {
        let img = flat(
            80,
            60,
            &[
                [1, 2, 3, 255],
                [4, 5, 6, 255],
                [7, 8, 9, 255],
                [250, 250, 250, 255],
            ],
        );
        let mut input = Vec::new();
        image_webp::WebPEncoder::new(&mut input)
            .encode(&img.rgba, 80, 60, image_webp::ColorType::Rgba8)
            .unwrap();
        let out = compress(&input, &Options::default()).unwrap();
        match out {
            Outcome::Shrunk {
                format,
                bytes,
                lossless,
                ..
            } => {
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
        assert_eq!(
            compress(&once, &Options::default()).unwrap(),
            Outcome::AlreadySmall {
                format: Format::Png
            },
            "the output of one pass is as small as the next pass gets"
        );
    }

    #[test]
    fn errors_name_what_went_wrong() {
        assert_eq!(
            compress(b"hello", &Options::default()),
            Err(Error::Unrecognised)
        );
        assert!(matches!(
            compress(&png_of(&grey(8, 8))[..40], &Options::default()),
            Err(Error::Decode(_))
        ));
        let one_bit = |w: u32, h: u32| {
            let mut big = Vec::new();
            let mut e = png::Encoder::new(&mut big, w, h);
            e.set_color(png::ColorType::Grayscale);
            e.set_depth(png::BitDepth::One);
            e.write_header()
                .unwrap()
                .write_image_data(&vec![0u8; (w as usize).div_ceil(8) * h as usize])
                .unwrap();
            big
        };
        assert_eq!(
            compress(&one_bit(6_000, 4_000), &Options::default()),
            Err(Error::TooLarge {
                width: 6_000,
                height: 4_000
            }),
            "too many pixels"
        );
        assert_eq!(
            compress(&one_bit(20_000, 1), &Options::default()),
            Err(Error::TooLarge {
                width: 20_000,
                height: 1
            }),
            "too wide for the row buffers"
        );
        assert_eq!(
            compress(&one_bit(1, 20_000), &Options::default()),
            Err(Error::TooLarge {
                width: 1,
                height: 20_000
            }),
            "too tall"
        );
        assert!(
            compress(&one_bit(MAX_SIDE, 1), &Options::default()).is_ok(),
            "exactly the side limit"
        );
        assert!(
            probe(&one_bit(1, 20_000)).is_err(),
            "the probe refuses the same"
        );
    }

    #[test]
    fn sixteen_bit_pngs_are_lossy_only() {
        let mut input = Vec::new();
        let mut e = png::Encoder::new(&mut input, 4, 4);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Sixteen);
        let data: Vec<u8> = (0..4 * 4 * 6).map(|i| (i * 37 % 256) as u8).collect();
        e.write_header().unwrap().write_image_data(&data).unwrap();
        assert!(matches!(
            compress(
                &input,
                &Options {
                    mode: Mode::Lossless,
                    ..Options::default()
                }
            ),
            Err(Error::Unsupported(_))
        ));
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
        for name in [
            "photo.jpg",
            "screenshot.png",
            "icon.png",
            "gradient.png",
            "photo.webp",
        ] {
            let input = std::fs::read(dir.join(name)).unwrap();
            let original = decode(&input).unwrap();
            assert_eq!(
                probe(&input).unwrap(),
                Probe {
                    format: original.format,
                    width: original.image.width,
                    height: original.image.height
                },
                "{name}"
            );
            for mode in [Mode::Lossless, Mode::Lossy] {
                let out = compress(
                    &input,
                    &Options {
                        mode,
                        ..Options::default()
                    },
                )
                .unwrap();
                if let Outcome::Shrunk {
                    bytes,
                    lossless,
                    format,
                    ..
                } = out
                {
                    assert_eq!(format, original.format);
                    let back = decode(&bytes).unwrap();
                    assert_eq!(
                        (back.image.width, back.image.height),
                        (original.image.width, original.image.height),
                        "{name}"
                    );
                    // Transparent stays transparent, in either mode (icon.png lost 33 such pixels to dithering).
                    let opened = back
                        .image
                        .pixels()
                        .zip(original.image.pixels())
                        .filter(|(b, o)| o[3] == 0 && b[3] != 0)
                        .count();
                    assert_eq!(
                        opened, 0,
                        "{name} {mode:?}: transparent pixels made visible"
                    );
                    if lossless {
                        assert_eq!(back.image, original.image, "{name} {mode:?}");
                    } else {
                        assert!(
                            psnr(&original.image, &back.image) > 30.0,
                            "{name} {mode:?}: {}",
                            psnr(&original.image, &back.image)
                        );
                    }
                }
            }
        }
    }

    fn shrunk(input: &[u8], options: &Options) -> (Vec<u8>, bool, (u32, u32)) {
        match compress(input, options).unwrap() {
            Outcome::Shrunk {
                bytes,
                lossless,
                width,
                height,
                ..
            } => {
                let p = probe(&bytes).unwrap();
                assert_eq!((p.width, p.height), (width, height));
                (bytes, lossless, (width, height))
            }
            other => panic!("{other:?}"),
        }
    }

    fn testdata(name: &str) -> Vec<u8> {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/");
        std::fs::read(format!("{dir}{name}")).unwrap()
    }

    #[test]
    fn a_longer_side_over_the_limit_is_brought_to_it() {
        for name in ["photo.jpg", "gradient.png"] {
            let input = testdata(name);
            for mode in [Mode::Lossy, Mode::Lossless] {
                let options = Options {
                    mode,
                    max_side: Some(200),
                    ..Options::default()
                };
                let (_, lossless, size) = shrunk(&input, &options);
                assert_eq!(size.0.max(size.1), 200, "{name}");
                assert!(!lossless, "{name}: fewer pixels are not the same pixels");
            }
        }
    }

    /// A form that takes 100 KB takes 100,000 bytes at least, however it counts.
    #[test]
    fn a_limit_in_bytes_is_kept() {
        for (name, limits) in [
            ("photo.jpg", [200_000, 60_000, 8_000]),
            ("gradient.png", [100_000, 30_000, 4_000]),
            ("screenshot.png", [20_000, 8_000, 2_000]),
        ] {
            let input = testdata(name);
            for limit in limits {
                let options = Options {
                    max_bytes: Some(limit),
                    ..Options::default()
                };
                let (bytes, _, size) = shrunk(&input, &options);
                let len = bytes.len() as u64;
                assert!(len <= limit, "{name}: {len} of {limit}, {size:?}");
                assert!(
                    len * 2 > limit,
                    "{name}: {len} of {limit} is far too small, {size:?}"
                );
            }
        }
    }

    /// Regression: the last try was given back though an earlier one was smaller, and nothing went under 16 pixels.
    #[test]
    fn the_smallest_try_counts_and_an_icon_shrinks_too() {
        let mut v = 7u32;
        let mut noise = || {
            v = v.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (v >> 16) as u8
        };
        let rgba: Vec<u8> = (0..16 * 16 * 4).map(|_| noise()).collect();
        let meta = Metadata::default();
        let icon = png_codec::encode_lossless(&Image::new(16, 16, rgba).unwrap(), &meta);
        let limited = |input: &[u8], max_bytes| {
            let options = Options {
                max_bytes: Some(max_bytes),
                ..Options::default()
            };
            match compress(input, &options).unwrap() {
                Outcome::Shrunk { bytes, .. } => bytes.len() as u64,
                Outcome::AlreadySmall { .. } => input.len() as u64,
            }
        };
        assert!(icon.len() > 1_000);
        assert!(limited(&icon, 400) <= 400);
        // Two colours in a fine pattern: next to nothing as they are, thousands of greys once made smaller.
        let pattern = |i: u32| {
            if (i % 401 + i / 401).is_multiple_of(2) {
                0
            } else {
                255
            }
        };
        let rgba = (0..401 * 401).flat_map(|i| [pattern(i), pattern(i), pattern(i), 255]);
        let two = Image::new(401, 401, rgba.collect()).unwrap();
        let input = png_codec::encode_lossless(&two, &meta);
        let plain = limited(&input, u64::MAX);
        assert!(limited(&input, plain - 1) <= plain);
    }

    /// Regression: beside a large EXIF block each try was hardly smaller than the one before, and they ran out.
    #[test]
    fn what_fits_only_as_a_pixel_is_found() {
        use decode::fixtures::{exif_with_orientation, png_chunk, with_chunks_after_ihdr};
        let mut exif = exif_with_orientation(1);
        exif.resize(30_000, 0);
        let plain = testing::png_of(&testing::gradient(600, 400, false));
        let input = with_chunks_after_ihdr(&plain, &[png_chunk(b"eXIf", &exif)]);
        let pixel = Options {
            max_side: Some(1),
            ..Options::default()
        };
        let least = shrunk(&input, &pixel).0.len() as u64;
        let options = Options {
            max_bytes: Some(least),
            ..Options::default()
        };
        assert!(shrunk(&input, &options).0.len() as u64 <= least);
    }

    /// Regression: colour was only halved together with the quality, and not at all where that could go no lower.
    #[test]
    fn a_jpeg_gives_up_fine_colour_before_anything_else() {
        let picture = testing::gradient(320, 240, false);
        let plain = Metadata::default();
        let input = jpeg::encode(&picture, 100, false, &plain).unwrap();
        for quality in [LEAST_QUALITY - 10, LEAST_QUALITY, 80] {
            let options = |half_colour, max_bytes| Options {
                quality,
                half_colour,
                max_bytes,
                ..Options::default()
            };
            let whole = shrunk(&input, &options(false, None)).0;
            let half = shrunk(&input, &options(true, None)).0;
            assert!(half.len() < whole.len(), "{quality}");
            let limit = Some(half.len() as u64);
            let (bytes, _, size) = shrunk(&input, &options(false, limit));
            assert_eq!(size, (320, 240));
            assert!(bytes == half, "{quality}: {} of {limit:?}", bytes.len());
        }
    }

    #[test]
    fn a_limit_gives_up_quality_first_and_nothing_in_lossless_mode() {
        let input = testdata("photo.jpg");
        let p = probe(&input).unwrap();
        let limit = |max_bytes| Options {
            max_bytes: Some(max_bytes),
            ..Options::default()
        };
        assert_eq!(shrunk(&input, &limit(230_000)).2, (p.width, p.height));
        // One that fits as it is comes out as without a limit.
        let free = compress(&input, &Options::default()).unwrap();
        assert_eq!(compress(&input, &limit(1 << 30)).unwrap(), free);
        let input = testdata("gradient.png");
        let options = Options {
            mode: Mode::Lossless,
            ..limit(1_000)
        };
        let (bytes, lossless, _) = shrunk(&input, &options);
        assert!(lossless && bytes.len() > 1_000);
    }

    #[test]
    fn fewer_colours_make_a_smaller_png() {
        let input = testdata("gradient.png");
        let colours = |colours| Options {
            colours,
            ..Options::default()
        };
        let (many, few) = (
            shrunk(&input, &colours(256)).0,
            shrunk(&input, &colours(64)).0,
        );
        assert!(few.len() < many.len());
        assert!(decode(&few).unwrap().image.colours(64).is_some());
    }
}

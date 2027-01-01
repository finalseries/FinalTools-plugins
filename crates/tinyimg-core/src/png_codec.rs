//! PNG out. Lossless means the pixels, not the bytes: the picture is written again in the narrowest layout that
//! holds it exactly (grey where red, green and blue agree; no alpha where it is all 255; a palette of 1, 2, 4 or 8
//! bits where 256 colours suffice), with the filter that compresses best and deflate at its highest level. Of the
//! ancillary chunks, those that change how the pixels are shown go out byte for byte as they came in (`iCCP`,
//! `gAMA`, `cHRM`, `sRGB`, `cICP`, `mDCV`, `cLLI`) and so does `eXIf`, right after `IHDR`; text, time and the rest
//! are dropped (a viewer shows the pixels the same without them, and they are often most of a small file). An ICC
//! profile keeps the channels it is for: grey layouts only under a `GRAY` profile, none under an `RGB ` one.

use std::borrow::Cow;

use crate::decode::Channels;
use crate::quant::Quantized;
use crate::{Image, Metadata};

/// How the pixels are laid out in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Layout {
    Grey8,
    GreyAlpha8,
    Rgb8,
    Rgba8,
    /// `palette` has fully transparent entries first, then by rising alpha, so `tRNS` stops at the last entry under
    /// 255; `depth` is 1, 2, 4 or 8.
    Indexed {
        palette: Vec<[u8; 4]>,
        depth: u8,
    },
}

impl Layout {
    fn channels(&self) -> usize {
        match self {
            Layout::Grey8 => 1,
            Layout::GreyAlpha8 => 2,
            Layout::Rgb8 => 3,
            Layout::Rgba8 => 4,
            Layout::Indexed { .. } => 1,
        }
    }

    fn depth(&self) -> u8 {
        match self {
            Layout::Indexed { depth, .. } => *depth,
            _ => 8,
        }
    }

    fn colour_type(&self) -> png::ColorType {
        match self {
            Layout::Grey8 => png::ColorType::Grayscale,
            Layout::GreyAlpha8 => png::ColorType::GrayscaleAlpha,
            Layout::Rgb8 => png::ColorType::Rgb,
            Layout::Rgba8 => png::ColorType::Rgba,
            Layout::Indexed { .. } => png::ColorType::Indexed,
        }
    }

    /// Bytes per unfiltered row.
    fn row_bytes(&self, width: u32) -> usize {
        (width as usize * self.channels() * self.depth() as usize).div_ceil(8)
    }
}

/// The bit depth a palette of `n` entries needs.
pub(crate) fn palette_depth(n: usize) -> u8 {
    match n {
        0..=2 => 1,
        3..=4 => 2,
        5..=16 => 4,
        _ => 8,
    }
}

/// Transparent first, then by alpha, then by colour: `tRNS` lists alphas up to the last one under 255 only.
fn order_palette(palette: &mut [[u8; 4]]) {
    palette.sort_by_key(|c| (c[3], c[0], c[1], c[2]));
}

/// The narrowest exact layout for `image` within `channels`. Under [`Channels::Colour`] no grey layout is chosen
/// (a palette still is: its entries are RGB); under [`Channels::Grey`] only the grey ones, which the caller makes
/// sure fit (`image` is grey).
pub(crate) fn choose_layout(image: &Image, channels: Channels) -> Layout {
    let opaque = image.is_opaque();
    if channels == Channels::Grey {
        return if opaque {
            Layout::Grey8
        } else {
            Layout::GreyAlpha8
        };
    }
    let grey = channels == Channels::Any && image.is_grey();
    if let Some(mut palette) = image.colours(256) {
        // An opaque grey picture of over 16 shades is as many bytes as a palette of 8 bits, minus the palette.
        if !(grey && opaque && palette.len() > 16) {
            order_palette(&mut palette);
            let depth = palette_depth(palette.len());
            return Layout::Indexed { palette, depth };
        }
    }
    match (grey, opaque) {
        (true, true) => Layout::Grey8,
        (true, false) => Layout::GreyAlpha8,
        (false, true) => Layout::Rgb8,
        (false, false) => Layout::Rgba8,
    }
}

/// The unfiltered rows of `image` in `layout`, bits packed most significant first where the depth is under 8.
/// Borrowed when the layout is the pixels as they are, so the largest picture is not copied.
fn rows<'a>(image: &'a Image, layout: &Layout) -> Cow<'a, [u8]> {
    let width = image.width as usize;
    let mut out = Vec::with_capacity(layout.row_bytes(image.width) * image.height as usize);
    match layout {
        Layout::Grey8 => out.extend(image.pixels().map(|p| p[0])),
        Layout::GreyAlpha8 => out.extend(image.pixels().flat_map(|p| [p[0], p[3]])),
        Layout::Rgb8 => out.extend(image.pixels().flat_map(|p| [p[0], p[1], p[2]])),
        Layout::Rgba8 => return Cow::Borrowed(&image.rgba),
        Layout::Indexed { palette, depth } => {
            let index_of = |p: [u8; 4]| {
                palette
                    .iter()
                    .position(|c| *c == p)
                    .expect("every colour is in the palette") as u8
            };
            let mut lookup = std::collections::HashMap::new();
            let indices: Vec<u8> = image
                .pixels()
                .map(|p| *lookup.entry(p).or_insert_with(|| index_of(p)))
                .collect();
            pack(&indices, width, *depth, &mut out);
        }
    }
    Cow::Owned(out)
}

/// Rows of `indices` packed at `depth` bits a pixel.
fn pack(indices: &[u8], width: usize, depth: u8, out: &mut Vec<u8>) {
    if depth == 8 {
        out.extend_from_slice(indices);
        return;
    }
    let per_byte = 8 / depth as usize;
    for row in indices.chunks_exact(width) {
        for group in row.chunks(per_byte) {
            let mut byte = 0u8;
            for (i, &v) in group.iter().enumerate() {
                byte |= v << (8 - depth as usize * (i + 1));
            }
            out.push(byte);
        }
    }
}

/// The smallest lossless PNG of `image` this module can make, `meta` written back. A profile for other channels
/// than grey or colour is the caller's to refuse ([`Metadata::channels`]); here it counts as none.
pub fn encode_lossless(image: &Image, meta: &Metadata) -> Vec<u8> {
    let channels = match meta.channels() {
        Ok(Channels::Grey) if !image.is_grey() => Channels::Colour,
        Ok(c) => c,
        Err(_) => Channels::Any,
    };
    let layout = choose_layout(image, channels);
    let data = rows(image, &layout);
    encode_layout(image.width, image.height, &layout, &data, meta)
}

/// A quantized picture as a palette PNG, `meta` written back.
pub fn encode_indexed(q: &Quantized, meta: &Metadata) -> Vec<u8> {
    let mut palette = q.palette.clone();
    order_palette(&mut palette);
    let remap: Vec<u8> = q
        .palette
        .iter()
        .map(|c| palette.iter().position(|d| d == c).unwrap_or(0) as u8)
        .collect();
    let indices: Vec<u8> = q.indices.iter().map(|&i| remap[i as usize]).collect();
    let depth = palette_depth(palette.len());
    let layout = Layout::Indexed { palette, depth };
    let mut data = Vec::with_capacity(layout.row_bytes(q.width) * q.height as usize);
    pack(&indices, q.width as usize, depth, &mut data);
    drop(indices);
    encode_layout(q.width, q.height, &layout, &data, meta)
}

const FILTERS: [png::Filter; 7] = [
    png::Filter::NoFilter,
    png::Filter::Sub,
    png::Filter::Up,
    png::Filter::Avg,
    png::Filter::Paeth,
    png::Filter::Adaptive,
    png::Filter::MinEntropy,
];
/// Deflate level of the ranking pass: fast, and it orders the filters the way the full level does.
const QUICK: u8 = 1;
const FULL: u8 = 9;

/// Each filter's size at the quick level, best first: a flat picture wants no filter, a smooth one `Sub` or
/// `Paeth`, and the adaptive heuristics are not always right, so all seven are tried cheaply.
fn rank_filters(
    width: u32,
    height: u32,
    layout: &Layout,
    data: &[u8],
) -> Vec<(png::Filter, usize)> {
    let mut ranked: Vec<(png::Filter, usize)> = FILTERS
        .iter()
        .map(|&f| {
            (
                f,
                with_png_crate(width, height, layout, data, f, QUICK).len(),
            )
        })
        .filter(|(_, n)| *n > 0)
        .collect();
    ranked.sort_by_key(|(_, n)| *n);
    ranked
}

/// Every candidate encoding of `image` with its name, size and time, for the measurement in `examples/compare.rs`.
#[doc(hidden)]
pub fn candidates(image: &Image) -> Vec<(String, usize, u128)> {
    let layout = choose_layout(image, Channels::Any);
    let data = rows(image, &layout);
    let mut out = Vec::new();
    let t = std::time::Instant::now();
    let ranked = rank_filters(image.width, image.height, &layout, &data);
    out.push((
        format!("ranking pass ({:?} first)", ranked.first().map(|r| r.0)),
        ranked.first().map_or(0, |r| r.1),
        t.elapsed().as_millis(),
    ));
    for filter in FILTERS {
        let t = std::time::Instant::now();
        let bytes = with_png_crate(image.width, image.height, &layout, &data, filter, FULL);
        out.push((format!("{filter:?}"), bytes.len(), t.elapsed().as_millis()));
    }
    out
}

/// The smaller of the two best-ranked filters at the full deflate level, one candidate held at a time, with
/// `meta.png_chunks` put in after `IHDR`.
fn encode_layout(
    width: u32,
    height: u32,
    layout: &Layout,
    data: &[u8],
    meta: &Metadata,
) -> Vec<u8> {
    let ranked = rank_filters(width, height, layout, data);
    let mut best: Vec<u8> = Vec::new();
    for (filter, _) in ranked.iter().take(2) {
        let candidate = with_png_crate(width, height, layout, data, *filter, FULL);
        if !candidate.is_empty() && (best.is_empty() || candidate.len() < best.len()) {
            best = candidate;
        }
    }
    if !meta.png_chunks.is_empty() && best.get(12..16) == Some(b"IHDR") {
        // The signature (8 bytes) and `IHDR` (4 length, 4 type, 13 data, 4 CRC) come first in every PNG.
        best.splice(IHDR_END..IHDR_END, meta.png_chunks.iter().copied());
    }
    best
}

/// Where the first chunk after `IHDR` starts.
const IHDR_END: usize = 8 + 4 + 4 + 13 + 4;

/// `tRNS` for a palette: the alphas up to the last entry that is not opaque; none when all are.
fn trns(palette: &[[u8; 4]]) -> Option<Vec<u8>> {
    let last = palette.iter().rposition(|c| c[3] != 255)?;
    Some(palette[..=last].iter().map(|c| c[3]).collect())
}

fn with_png_crate(
    width: u32,
    height: u32,
    layout: &Layout,
    data: &[u8],
    filter: png::Filter,
    level: u8,
) -> Vec<u8> {
    let mut info = png::Info::with_size(width, height);
    info.color_type = layout.colour_type();
    info.bit_depth = match layout.depth() {
        1 => png::BitDepth::One,
        2 => png::BitDepth::Two,
        4 => png::BitDepth::Four,
        _ => png::BitDepth::Eight,
    };
    if let Layout::Indexed { palette, .. } = layout {
        info.palette = Some(
            palette
                .iter()
                .flat_map(|c| [c[0], c[1], c[2]])
                .collect::<Vec<u8>>()
                .into(),
        );
        info.trns = trns(palette).map(Cow::Owned);
    }
    let mut out = Vec::new();
    let Ok(mut encoder) = png::Encoder::with_info(&mut out, info) else {
        return Vec::new();
    };
    encoder.set_deflate_compression(png::DeflateCompression::Level(level));
    encoder.set_filter(filter);
    let written = encoder
        .write_header()
        .and_then(|mut w| w.write_image_data(data).and_then(|()| w.finish()));
    if written.is_err() {
        return Vec::new();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode;
    use crate::decode::fixtures::*;
    use crate::testing::*;

    #[test]
    fn the_layout_is_the_narrowest_that_is_exact() {
        assert_eq!(choose_layout(&grey(40, 40), Channels::Any), Layout::Grey8);
        assert_eq!(
            choose_layout(&gradient(40, 40, false), Channels::Any),
            Layout::Rgb8
        );
        assert_eq!(
            choose_layout(&gradient(40, 40, true), Channels::Any),
            Layout::Rgba8
        );
        let two = flat(20, 20, &[[0, 0, 0, 255], [255, 255, 255, 255]]);
        assert_eq!(
            choose_layout(&two, Channels::Any),
            Layout::Indexed {
                palette: vec![[0, 0, 0, 255], [255, 255, 255, 255]],
                depth: 1
            }
        );
        let three = flat(20, 20, &[[9, 9, 9, 255], [1, 1, 1, 255], [5, 5, 5, 255]]);
        assert!(
            matches!(
                choose_layout(&three, Channels::Any),
                Layout::Indexed { depth: 2, .. }
            ),
            "grey with few shades is still a palette"
        );
        let mut g = grey(40, 40);
        g.rgba[7] = 0;
        assert_eq!(choose_layout(&g, Channels::Any), Layout::GreyAlpha8);
        assert_eq!(
            choose_layout(&g, Channels::Colour),
            Layout::Rgba8,
            "no grey layout under an RGB profile"
        );
        assert!(!matches!(
            choose_layout(&grey(40, 40), Channels::Colour),
            Layout::Grey8 | Layout::GreyAlpha8
        ));
        assert_eq!(
            choose_layout(&three, Channels::Grey),
            Layout::Grey8,
            "no palette under a GRAY profile"
        );
        assert_eq!(choose_layout(&g, Channels::Grey), Layout::GreyAlpha8);
        let with_alpha = flat(20, 20, &[[1, 2, 3, 255], [1, 2, 3, 0], [4, 5, 6, 128]]);
        let Layout::Indexed { palette, depth } = choose_layout(&with_alpha, Channels::Any) else {
            panic!()
        };
        assert_eq!(depth, 2);
        assert_eq!(
            palette,
            vec![[1, 2, 3, 0], [4, 5, 6, 128], [1, 2, 3, 255]],
            "transparent first, opaque last, hidden colour kept"
        );
        assert_eq!(trns(&palette), Some(vec![0, 128]));
        assert_eq!(trns(&[[1, 1, 1, 255]]), None);
        // Two transparent colours are two palette entries: the hidden colour is part of the picture.
        let two_hidden = flat(20, 20, &[[1, 2, 3, 0], [9, 9, 9, 0], [4, 5, 6, 255]]);
        let Layout::Indexed { palette, .. } = choose_layout(&two_hidden, Channels::Any) else {
            panic!()
        };
        assert_eq!(palette.len(), 3);
    }

    #[test]
    fn packed_depths_round_trip_through_a_decoder() {
        for n in [2usize, 3, 4, 5, 16, 17, 200] {
            let colours: Vec<[u8; 4]> = (0..n)
                .map(|i| {
                    [
                        (i * 37 % 256) as u8,
                        (i * 91 % 256) as u8,
                        (i * 11 % 256) as u8,
                        if i % 5 == 0 { 100 } else { 255 },
                    ]
                })
                .collect();
            let img = flat(33, 17, &colours);
            let bytes = encode_lossless(&img, &Metadata::default());
            assert_eq!(decode(&bytes).unwrap().image, img, "{n} colours");
        }
    }

    #[test]
    fn a_quantized_picture_is_written_as_a_palette() {
        let q = Quantized {
            width: 4,
            height: 2,
            palette: vec![[1, 1, 1, 255], [0, 0, 0, 0], [2, 2, 2, 255]],
            indices: vec![0, 1, 2, 0, 1, 1, 2, 2],
        };
        let bytes = encode_indexed(&q, &Metadata::default());
        let back = decode(&bytes).unwrap().image;
        let expected: Vec<u8> = q
            .indices
            .iter()
            .flat_map(|&i| q.palette[i as usize])
            .collect();
        assert_eq!(back.rgba, expected);
    }

    /// Regression: gAMA, cHRM, iCCP, sRGB and eXIf used to be dropped, so the output showed in other colours and
    /// lost its orientation. They come out byte for byte, `sRGB` next to a gamma of its own and `cICP` included.
    #[test]
    fn colour_chunks_and_exif_come_out_as_they_went_in() {
        let colour_type = |bytes: &[u8]| {
            let mut d = png::Decoder::new(std::io::Cursor::new(bytes.to_vec()));
            d.set_transformations(png::Transformations::IDENTITY);
            d.read_info().unwrap().info().color_type
        };
        let cases: [(Image, Option<&[u8; 4]>); 5] = [
            (gradient(40, 30, true), Some(b"RGB ")),
            (gradient(40, 30, false), None),
            (grey(40, 30), Some(b"RGB ")),
            (grey(40, 30), Some(b"GRAY")),
            (flat(40, 30, &[[1, 2, 3, 255], [4, 5, 6, 0]]), Some(b"RGB ")),
        ];
        for (img, space) in cases {
            let input = png_with_colour_chunks(&img, space);
            let before = decode(&input).unwrap();
            assert!(!before.meta.png_chunks.is_empty());
            let lossless = encode_lossless(&before.image, &before.meta);
            let mut outputs = vec![lossless.clone()];
            if space != Some(b"GRAY") {
                outputs.push(encode_indexed(
                    &crate::quantize(&before.image, 0.5),
                    &before.meta,
                ));
            }
            for bytes in outputs {
                let after = decode(&bytes).unwrap();
                assert_eq!(after.meta, before.meta, "{space:?}");
                assert_eq!(
                    (after.image.width, after.image.height),
                    (img.width, img.height)
                );
            }
            assert_eq!(decode(&lossless).unwrap().image, img);
            match space {
                // A grey picture under an RGB profile keeps three channels (or a palette), as the profile is for.
                Some(b"RGB ") => assert!(!matches!(
                    colour_type(&lossless),
                    png::ColorType::Grayscale | png::ColorType::GrayscaleAlpha
                )),
                Some(b"GRAY") => assert!(matches!(
                    colour_type(&lossless),
                    png::ColorType::Grayscale | png::ColorType::GrayscaleAlpha
                )),
                _ => {}
            }
        }
    }
}

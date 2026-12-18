//! PNG out. Lossless means the pixels, not the bytes: the picture is written again in the narrowest layout that
//! holds it exactly (grey where red, green and blue agree; no alpha where it is all 255; a palette of 1, 2, 4 or 8
//! bits where 256 colours suffice), with the filter that compresses best and deflate at its highest level, and with
//! no ancillary chunk at all (text, time, gamma, colour profile: a viewer shows the pixels the same without them,
//! and they are often most of a small file). Under [`Effort::Smallest`] the same rows also go through zopfli, which
//! finds a few percent more at several times the cost, in a PNG this module writes chunk by chunk.

use crate::quant::Quantized;
use crate::{Effort, Image};

/// How the pixels are laid out in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Layout {
    Grey8,
    GreyAlpha8,
    Rgb8,
    Rgba8,
    /// `palette` has fully transparent entries first, then by rising alpha, so `tRNS` stops at the last entry under
    /// 255; `depth` is 1, 2, 4 or 8.
    Indexed { palette: Vec<[u8; 4]>, depth: u8 },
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

/// The narrowest exact layout for `image`.
pub(crate) fn choose_layout(image: &Image) -> Layout {
    let opaque = image.is_opaque();
    let grey = image.is_grey();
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
fn rows(image: &Image, layout: &Layout) -> Vec<u8> {
    let width = image.width as usize;
    let mut out = Vec::with_capacity(layout.row_bytes(image.width) * image.height as usize);
    match layout {
        Layout::Grey8 => out.extend(image.pixels().map(|p| p[0])),
        Layout::GreyAlpha8 => out.extend(image.pixels().flat_map(|p| [p[0], p[3]])),
        Layout::Rgb8 => out.extend(image.pixels().flat_map(|p| [p[0], p[1], p[2]])),
        Layout::Rgba8 => out.extend_from_slice(&image.rgba),
        Layout::Indexed { palette, depth } => {
            let index_of = |p: [u8; 4]| {
                let p = if p[3] == 0 { [0, 0, 0, 0] } else { p };
                palette.iter().position(|c| *c == p).expect("every colour is in the palette") as u8
            };
            let mut lookup = std::collections::HashMap::new();
            let indices: Vec<u8> = image.pixels().map(|p| *lookup.entry(p).or_insert_with(|| index_of(p))).collect();
            pack(&indices, width, *depth, &mut out);
        }
    }
    out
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

/// The smallest lossless PNG of `image` this module can make under `effort`.
pub fn encode_lossless(image: &Image, effort: Effort) -> Vec<u8> {
    let layout = choose_layout(image);
    let data = rows(image, &layout);
    encode_layout(image.width, image.height, &layout, &data, effort)
}

/// A quantized picture as a palette PNG.
pub fn encode_indexed(q: &Quantized, effort: Effort) -> Vec<u8> {
    let mut palette = q.palette.clone();
    let before = palette.clone();
    order_palette(&mut palette);
    let remap: Vec<u8> = before.iter().map(|c| palette.iter().position(|d| d == c).unwrap_or(0) as u8).collect();
    let indices: Vec<u8> = q.indices.iter().map(|&i| remap[i as usize]).collect();
    let depth = palette_depth(palette.len());
    let layout = Layout::Indexed { palette, depth };
    let mut data = Vec::with_capacity(layout.row_bytes(q.width) * q.height as usize);
    pack(&indices, q.width as usize, depth, &mut data);
    encode_layout(q.width, q.height, &layout, &data, effort)
}

/// How the rows are filtered when this module writes the PNG itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Strategy {
    /// One of the five filters, 0 to 4, on every row.
    Fixed(u8),
    /// Per row, the filter whose output has the smallest sum of absolute values.
    Adaptive,
}

const FILTERS: [png::Filter; 7] = [png::Filter::NoFilter, png::Filter::Sub, png::Filter::Up, png::Filter::Avg, png::Filter::Paeth, png::Filter::Adaptive, png::Filter::MinEntropy];
/// Deflate level of the ranking pass: fast, and it orders the filters the way the full level does.
const QUICK: u8 = 1;
const FULL: u8 = 9;
/// Rows above this size skip zopfli even under [`Effort::Smallest`]: minutes of work for a picture that large.
const ZOPFLI_LIMIT: usize = 24 << 20;

/// Each filter's size at the quick level, best first: a flat picture wants no filter, a smooth one `Sub` or
/// `Paeth`, and the adaptive heuristics are not always right, so all seven are tried cheaply.
fn rank_filters(width: u32, height: u32, layout: &Layout, data: &[u8]) -> Vec<(png::Filter, usize)> {
    let mut ranked: Vec<(png::Filter, usize)> = FILTERS.iter().map(|&f| (f, with_png_crate(width, height, layout, data, f, QUICK).len())).filter(|(_, n)| *n > 0).collect();
    ranked.sort_by_key(|(_, n)| *n);
    ranked
}

fn strategy_of(filter: png::Filter) -> Strategy {
    match filter {
        png::Filter::NoFilter => Strategy::Fixed(0),
        png::Filter::Sub => Strategy::Fixed(1),
        png::Filter::Up => Strategy::Fixed(2),
        png::Filter::Avg => Strategy::Fixed(3),
        png::Filter::Paeth => Strategy::Fixed(4),
        _ => Strategy::Adaptive,
    }
}

/// Every candidate encoding of `image` with its name, size and time, for the measurement in `examples/compare.rs`.
#[doc(hidden)]
pub fn candidates(image: &Image, effort: Effort) -> Vec<(String, usize, u128)> {
    let layout = choose_layout(image);
    let data = rows(image, &layout);
    let mut out = Vec::new();
    let t = std::time::Instant::now();
    let ranked = rank_filters(image.width, image.height, &layout, &data);
    out.push((format!("ranking pass ({:?} first)", ranked.first().map(|r| r.0)), ranked.first().map_or(0, |r| r.1), t.elapsed().as_millis()));
    for filter in FILTERS {
        let t = std::time::Instant::now();
        let bytes = with_png_crate(image.width, image.height, &layout, &data, filter, FULL);
        out.push((format!("{filter:?}"), bytes.len(), t.elapsed().as_millis()));
    }
    if effort == Effort::Smallest {
        if let Some((best, _)) = ranked.first() {
            let t = std::time::Instant::now();
            let bytes = with_zopfli(image.width, image.height, &layout, &data, strategy_of(*best)).unwrap_or_default();
            out.push((format!("zopfli {:?}", strategy_of(*best)), bytes.len(), t.elapsed().as_millis()));
        }
    }
    out
}

/// The smallest of: the two best-ranked filters at the full deflate level, and under [`Effort::Smallest`] the
/// best-ranked filter through zopfli.
fn encode_layout(width: u32, height: u32, layout: &Layout, data: &[u8], effort: Effort) -> Vec<u8> {
    let ranked = rank_filters(width, height, layout, data);
    let mut candidates: Vec<Vec<u8>> = ranked.iter().take(2).map(|(f, _)| with_png_crate(width, height, layout, data, *f, FULL)).collect();
    if effort == Effort::Smallest && data.len() <= ZOPFLI_LIMIT {
        if let Some((best, _)) = ranked.first() {
            if let Some(z) = with_zopfli(width, height, layout, data, strategy_of(*best)) {
                candidates.push(z);
            }
        }
    }
    candidates.into_iter().filter(|c| !c.is_empty()).min_by_key(Vec::len).unwrap_or_default()
}

/// `tRNS` for a palette: the alphas up to the last entry that is not opaque; none when all are.
fn trns(palette: &[[u8; 4]]) -> Option<Vec<u8>> {
    let last = palette.iter().rposition(|c| c[3] != 255)?;
    Some(palette[..=last].iter().map(|c| c[3]).collect())
}

fn with_png_crate(width: u32, height: u32, layout: &Layout, data: &[u8], filter: png::Filter, level: u8) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(layout.colour_type());
    encoder.set_depth(match layout.depth() {
        1 => png::BitDepth::One,
        2 => png::BitDepth::Two,
        4 => png::BitDepth::Four,
        _ => png::BitDepth::Eight,
    });
    if let Layout::Indexed { palette, .. } = layout {
        encoder.set_palette(palette.iter().flat_map(|c| [c[0], c[1], c[2]]).collect::<Vec<u8>>());
        if let Some(t) = trns(palette) {
            encoder.set_trns(t);
        }
    }
    encoder.set_deflate_compression(png::DeflateCompression::Level(level));
    encoder.set_filter(filter);
    let written = encoder.write_header().and_then(|mut w| w.write_image_data(data).and_then(|()| w.finish()));
    if written.is_err() {
        return Vec::new();
    }
    out
}

/// The PNG written here: the rows filtered by `strategy`, zopfli for the zlib stream, the five chunks.
fn with_zopfli(width: u32, height: u32, layout: &Layout, data: &[u8], strategy: Strategy) -> Option<Vec<u8>> {
    let filtered = filter_rows(data, layout.row_bytes(width), layout.channels() * layout.depth() as usize, strategy);
    // Zopfli's cost is linear in iterations and the gain past a few is small; a large picture gets few.
    let iterations = match filtered.len() {
        0..=524_288 => 10,
        524_289..=2_097_152 => 5,
        2_097_153..=8_388_608 => 2,
        _ => 1,
    };
    let options = zopfli::Options { iteration_count: std::num::NonZeroU64::new(iterations)?, ..zopfli::Options::default() };
    let mut zlib = Vec::new();
    zopfli::compress(options, zopfli::Format::Zlib, &filtered[..], &mut zlib).ok()?;
    let mut out = Vec::with_capacity(zlib.len() + 128);
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[layout.depth(), layout.colour_type() as u8, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    if let Layout::Indexed { palette, .. } = layout {
        chunk(&mut out, b"PLTE", &palette.iter().flat_map(|c| [c[0], c[1], c[2]]).collect::<Vec<u8>>());
        if let Some(t) = trns(palette) {
            chunk(&mut out, b"tRNS", &t);
        }
    }
    chunk(&mut out, b"IDAT", &zlib);
    chunk(&mut out, b"IEND", &[]);
    Some(out)
}

/// Each row with its filter byte in front.
fn filter_rows(data: &[u8], row_bytes: usize, bits_per_pixel: usize, strategy: Strategy) -> Vec<u8> {
    let bpp = bits_per_pixel.div_ceil(8).max(1);
    let mut out = Vec::with_capacity(data.len() + data.len() / row_bytes.max(1) + 1);
    let mut previous: &[u8] = &[];
    let mut buffers: [Vec<u8>; 5] = Default::default();
    for row in data.chunks_exact(row_bytes) {
        let chosen = if strategy == Strategy::Adaptive {
            let mut best = 0;
            let mut best_sum = u64::MAX;
            for (kind, buffer) in buffers.iter_mut().enumerate() {
                apply_filter(kind as u8, row, previous, bpp, buffer);
                let sum: u64 = buffer.iter().map(|&b| u64::from((b as i8).unsigned_abs())).sum();
                if sum < best_sum {
                    best_sum = sum;
                    best = kind;
                }
            }
            best
        } else {
            let Strategy::Fixed(kind) = strategy else { unreachable!() };
            let kind = kind.min(4) as usize;
            apply_filter(kind as u8, row, previous, bpp, &mut buffers[kind]);
            kind
        };
        out.push(chosen as u8);
        out.extend_from_slice(&buffers[chosen]);
        previous = row;
    }
    out
}

/// One of the five PNG filters (0 none, 1 sub, 2 up, 3 average, 4 Paeth) applied to `row`.
fn apply_filter(kind: u8, row: &[u8], previous: &[u8], bpp: usize, out: &mut Vec<u8>) {
    out.clear();
    out.reserve(row.len());
    let up = |i: usize| if previous.is_empty() { 0u8 } else { previous[i] };
    let left = |i: usize| if i >= bpp { row[i - bpp] } else { 0 };
    let up_left = |i: usize| if i >= bpp && !previous.is_empty() { previous[i - bpp] } else { 0 };
    for (i, &x) in row.iter().enumerate() {
        let predicted = match kind {
            0 => 0,
            1 => left(i),
            2 => up(i),
            3 => ((u16::from(left(i)) + u16::from(up(i))) / 2) as u8,
            _ => paeth(left(i), up(i), up_left(i)),
        };
        out.push(x.wrapping_sub(predicted));
    }
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i16::from(a) + i16::from(b) - i16::from(c);
    let pa = (p - i16::from(a)).abs();
    let pb = (p - i16::from(b)).abs();
    let pc = (p - i16::from(c)).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// CRC-32 as PNG uses it (the IEEE polynomial, reflected), table built on the spot.
fn crc32(bytes: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (n, entry) in table.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *entry = c;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc = table[((crc ^ u32::from(b)) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode;
    use crate::testing::*;

    #[test]
    fn the_layout_is_the_narrowest_that_is_exact() {
        assert_eq!(choose_layout(&grey(40, 40)), Layout::Grey8);
        assert_eq!(choose_layout(&gradient(40, 40, false)), Layout::Rgb8);
        assert_eq!(choose_layout(&gradient(40, 40, true)), Layout::Rgba8);
        let two = flat(20, 20, &[[0, 0, 0, 255], [255, 255, 255, 255]]);
        assert_eq!(choose_layout(&two), Layout::Indexed { palette: vec![[0, 0, 0, 255], [255, 255, 255, 255]], depth: 1 });
        let three = flat(20, 20, &[[9, 9, 9, 255], [1, 1, 1, 255], [5, 5, 5, 255]]);
        assert!(matches!(choose_layout(&three), Layout::Indexed { depth: 2, .. }), "grey with few shades is still a palette");
        let mut g = grey(40, 40);
        g.rgba[7] = 0;
        assert_eq!(choose_layout(&g), Layout::GreyAlpha8);
        let with_alpha = flat(20, 20, &[[1, 2, 3, 255], [1, 2, 3, 0], [4, 5, 6, 128]]);
        let Layout::Indexed { palette, depth } = choose_layout(&with_alpha) else { panic!() };
        assert_eq!(depth, 2);
        assert_eq!(palette, vec![[0, 0, 0, 0], [4, 5, 6, 128], [1, 2, 3, 255]], "transparent first, opaque last");
        assert_eq!(trns(&palette), Some(vec![0, 128]));
        assert_eq!(trns(&[[1, 1, 1, 255]]), None);
    }

    #[test]
    fn packed_depths_round_trip_through_a_decoder() {
        for n in [2usize, 3, 4, 5, 16, 17, 200] {
            let colours: Vec<[u8; 4]> = (0..n).map(|i| [(i * 37 % 256) as u8, (i * 91 % 256) as u8, (i * 11 % 256) as u8, if i % 5 == 0 { 100 } else { 255 }]).collect();
            let img = flat(33, 17, &colours);
            let normal = encode_lossless(&img, Effort::Normal);
            let smallest = encode_lossless(&img, Effort::Smallest);
            assert_eq!(decode(&normal).unwrap().image, img, "{n} colours");
            assert_eq!(decode(&smallest).unwrap().image, img, "{n} colours, zopfli");
            assert!(smallest.len() <= normal.len(), "{n} colours: {} <= {}", smallest.len(), normal.len());
        }
    }

    #[test]
    fn the_hand_written_png_matches_the_crate_s_pixel_for_pixel() {
        for img in [grey(50, 31), gradient(50, 31, false), gradient(50, 31, true)] {
            let layout = choose_layout(&img);
            let data = rows(&img, &layout);
            let ours = with_zopfli(img.width, img.height, &layout, &data, Strategy::Adaptive).unwrap();
            let fixed = with_zopfli(img.width, img.height, &layout, &data, Strategy::Fixed(4)).unwrap();
            let theirs = with_png_crate(img.width, img.height, &layout, &data, png::Filter::Adaptive, FULL);
            assert_eq!(decode(&fixed).unwrap().image, img);
            assert_eq!(decode(&ours).unwrap().image, img);
            assert_eq!(decode(&theirs).unwrap().image, img);
        }
    }

    #[test]
    fn filters_are_the_specification_s() {
        assert_eq!(paeth(10, 20, 25), 10, "a is nearest the prediction");
        assert_eq!(paeth(10, 20, 5), 20, "b");
        assert_eq!(paeth(10, 20, 15), 15, "c");
        let mut out = Vec::new();
        apply_filter(1, &[10, 20, 35], &[], 1, &mut out);
        assert_eq!(out, vec![10, 10, 15]);
        apply_filter(2, &[10, 20, 35], &[1, 2, 3], 1, &mut out);
        assert_eq!(out, vec![9, 18, 32]);
        apply_filter(3, &[10, 20, 35], &[4, 4, 4], 1, &mut out);
        assert_eq!(out, vec![8, 13, 23]);
        let f = filter_rows(&[1, 1, 1, 1, 2, 2, 2, 2], 4, 8, Strategy::Fixed(0));
        assert_eq!(f, vec![0, 1, 1, 1, 1, 0, 2, 2, 2, 2]);
        let f = filter_rows(&[1, 1, 1, 1, 2, 2, 2, 2], 4, 8, Strategy::Fixed(2));
        assert_eq!(f, vec![2, 1, 1, 1, 1, 2, 1, 1, 1, 1]);
        let f = filter_rows(&[1, 1, 1, 1, 2, 2, 2, 2], 4, 8, Strategy::Adaptive);
        assert_eq!(f[0], 1, "a flat row is all zeros after Sub");
        assert_eq!(crc32(b"IEND"), 0xAE42_6082, "the IEND chunk's well-known CRC");
    }

    #[test]
    fn a_quantized_picture_is_written_as_a_palette() {
        let q = Quantized { width: 4, height: 2, palette: vec![[1, 1, 1, 255], [0, 0, 0, 0], [2, 2, 2, 255]], indices: vec![0, 1, 2, 0, 1, 1, 2, 2] };
        let bytes = encode_indexed(&q, Effort::Normal);
        let back = decode(&bytes).unwrap().image;
        let expected: Vec<u8> = q.indices.iter().flat_map(|&i| q.palette[i as usize]).collect();
        assert_eq!(back.rgba, expected);
    }
}

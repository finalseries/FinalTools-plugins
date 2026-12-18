//! PNG out. Lossless means the pixels, not the bytes: the picture is written again in the narrowest layout that
//! holds it exactly (grey where red, green and blue agree; no alpha where it is all 255; a palette of 1, 2, 4 or 8
//! bits where 256 colours suffice), with the filter that compresses best and deflate at its highest level, and with
//! no ancillary chunk at all (text, time, gamma, colour profile: a viewer shows the pixels the same without them,
//! and they are often most of a small file).

use crate::quant::Quantized;
use crate::Image;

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

/// The smallest lossless PNG of `image` this module can make.
pub fn encode_lossless(image: &Image) -> Vec<u8> {
    let layout = choose_layout(image);
    let data = rows(image, &layout);
    encode_layout(image.width, image.height, &layout, &data)
}

/// A quantized picture as a palette PNG.
pub fn encode_indexed(q: &Quantized) -> Vec<u8> {
    let mut palette = q.palette.clone();
    let before = palette.clone();
    order_palette(&mut palette);
    let remap: Vec<u8> = before.iter().map(|c| palette.iter().position(|d| d == c).unwrap_or(0) as u8).collect();
    let indices: Vec<u8> = q.indices.iter().map(|&i| remap[i as usize]).collect();
    let depth = palette_depth(palette.len());
    let layout = Layout::Indexed { palette, depth };
    let mut data = Vec::with_capacity(layout.row_bytes(q.width) * q.height as usize);
    pack(&indices, q.width as usize, depth, &mut data);
    encode_layout(q.width, q.height, &layout, &data)
}

const FILTERS: [png::Filter; 7] = [png::Filter::NoFilter, png::Filter::Sub, png::Filter::Up, png::Filter::Avg, png::Filter::Paeth, png::Filter::Adaptive, png::Filter::MinEntropy];
/// Deflate level of the ranking pass: fast, and it orders the filters the way the full level does.
const QUICK: u8 = 1;
const FULL: u8 = 9;

/// Each filter's size at the quick level, best first: a flat picture wants no filter, a smooth one `Sub` or
/// `Paeth`, and the adaptive heuristics are not always right, so all seven are tried cheaply.
fn rank_filters(width: u32, height: u32, layout: &Layout, data: &[u8]) -> Vec<(png::Filter, usize)> {
    let mut ranked: Vec<(png::Filter, usize)> = FILTERS.iter().map(|&f| (f, with_png_crate(width, height, layout, data, f, QUICK).len())).filter(|(_, n)| *n > 0).collect();
    ranked.sort_by_key(|(_, n)| *n);
    ranked
}

/// Every candidate encoding of `image` with its name, size and time, for the measurement in `examples/compare.rs`.
#[doc(hidden)]
pub fn candidates(image: &Image) -> Vec<(String, usize, u128)> {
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
    out
}

/// The smaller of the two best-ranked filters at the full deflate level.
fn encode_layout(width: u32, height: u32, layout: &Layout, data: &[u8]) -> Vec<u8> {
    let ranked = rank_filters(width, height, layout, data);
    ranked.iter().take(2).map(|(f, _)| with_png_crate(width, height, layout, data, *f, FULL)).filter(|c| !c.is_empty()).min_by_key(Vec::len).unwrap_or_default()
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
            let bytes = encode_lossless(&img);
            assert_eq!(decode(&bytes).unwrap().image, img, "{n} colours");
        }
    }

    #[test]
    fn a_quantized_picture_is_written_as_a_palette() {
        let q = Quantized { width: 4, height: 2, palette: vec![[1, 1, 1, 255], [0, 0, 0, 0], [2, 2, 2, 255]], indices: vec![0, 1, 2, 0, 1, 1, 2, 2] };
        let bytes = encode_indexed(&q);
        let back = decode(&bytes).unwrap().image;
        let expected: Vec<u8> = q.indices.iter().flat_map(|&i| q.palette[i as usize]).collect();
        assert_eq!(back.rgba, expected);
    }
}

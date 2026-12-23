//! Lossy PNG: a palette of at most 256 colours (NeuQuant, from `color_quant`) and Floyd-Steinberg dithering with a
//! chosen strength. The quantizer was picked against `quantette` and `exoquant` on the five pictures in `testdata/`:
//! `quantette` quantizes red, green and blue only, so a picture with transparency has no path through it; `exoquant`
//! took five to ten times longer than NeuQuant for a lower signal-to-noise ratio on every picture. The numbers are in
//! the pull request that added this crate.

use crate::Image;

/// How much of each pixel's rounding error is passed on to its neighbours: 1 is full Floyd-Steinberg, 0 is none.
/// Full dithering hides banding in gradients but makes the PNG several times larger (noise does not compress);
/// none keeps the file small but bands. Half is the middle: gradients stay smooth to the eye at a fraction of the
/// cost. Measured in `examples/compare.rs`.
pub const DEFAULT_DITHER: f32 = 0.5;

/// A palette picture ready for the PNG encoder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quantized {
    pub width: u32,
    pub height: u32,
    /// At most 256 entries; fully transparent entries first, so the `tRNS` chunk can stop early.
    pub palette: Vec<[u8; 4]>,
    /// One index a pixel.
    pub indices: Vec<u8>,
}

/// `image` reduced to at most 256 colours, dithered with `dither` of its error (0 to 1). The colour under a fully
/// transparent pixel is treated as black: invisible, and one value for all of them spends no palette entry and lets
/// the index rows repeat. (Lossy by nature; the caller decides whether to clear them in the picture itself, which
/// saves the copy made here otherwise.)
pub fn quantize(image: &Image, dither: f32) -> Quantized {
    quantize_to(image, crate::MAX_COLOURS, dither)
}

/// [`quantize`] to at most `colours`, 2 to 256.
pub fn quantize_to(image: &Image, colours: u16, dither: f32) -> Quantized {
    let n = (image.width as usize) * (image.height as usize);
    let any_transparent = image.pixels().any(|p| p[3] == 0);
    let hidden_colour = image
        .pixels()
        .any(|p| p[3] == 0 && (p[0] | p[1] | p[2]) != 0);
    let pixels: std::borrow::Cow<[u8]> = if hidden_colour {
        let mut copy = image.clone();
        copy.clear_transparent();
        std::borrow::Cow::Owned(copy.rgba)
    } else {
        std::borrow::Cow::Borrowed(&image.rgba)
    };
    // NeuQuant's sampling factor: 1 looks at every pixel, 10 at a tenth. Small pictures can afford everything;
    // a camera's picture takes 10 in a fraction of a second with no visible difference.
    let sample = if n <= 256 * 1024 {
        1
    } else if n <= 1024 * 1024 {
        3
    } else {
        10
    };
    let nq = color_quant::NeuQuant::new(sample, usize::from(colours), &pixels);
    let raw = nq.color_map_rgba();
    let mut palette: Vec<[u8; 4]> = raw.as_chunks::<4>().0.to_vec();
    // The network's entry for the transparent cluster lands near, not at, alpha 0; a cut-out must come back
    // exactly transparent, so the entry nearest to it becomes it.
    if any_transparent {
        let nearest = palette
            .iter()
            .enumerate()
            .min_by_key(|(_, c)| c.iter().map(|&v| i64::from(v).pow(2)).sum::<i64>())
            .map(|(i, _)| i)
            .unwrap_or(0);
        palette[nearest] = [0, 0, 0, 0];
    }
    palette.sort_by_key(|c| c[3] != 0);
    palette.dedup();
    let indices = remap(
        &pixels,
        image.width as usize,
        image.height as usize,
        &palette,
        dither.clamp(0.0, 1.0),
    );
    drop(pixels);
    Quantized {
        width: image.width,
        height: image.height,
        palette,
        indices,
    }
}

/// Exact nearest palette entry, found with the entries sorted by the sum of their channels: by Cauchy-Schwarz the
/// squared distance is at least a quarter of the squared difference of sums, so the search walks outward from the
/// query's sum and stops as soon as the sums alone rule the rest out, a dozen entries or so instead of 256. A
/// direct-mapped cache of recent colours in front of it catches the repeats a dithered row is full of.
struct Nearest {
    /// `(colour, index into the palette)` by rising sum of channels.
    sorted: Vec<([u8; 4], u8)>,
    sums: Vec<i32>,
    /// `(colour as a key, index)`; `key` is `u64::MAX` when the slot is empty.
    cache: Vec<(u64, u8)>,
}

impl Nearest {
    fn new(palette: &[[u8; 4]]) -> Self {
        let mut sorted: Vec<([u8; 4], u8)> = palette
            .iter()
            .enumerate()
            .map(|(i, &c)| (c, i as u8))
            .collect();
        sorted.sort_by_key(|(c, _)| c.iter().map(|&v| i32::from(v)).sum::<i32>());
        let sums = sorted
            .iter()
            .map(|(c, _)| c.iter().map(|&v| i32::from(v)).sum::<i32>())
            .collect();
        Nearest {
            sorted,
            sums,
            cache: vec![(u64::MAX, 0); 1 << 16],
        }
    }

    fn of(&mut self, p: [i32; 4]) -> usize {
        let key = u64::from(u32::from_be_bytes([
            p[0] as u8, p[1] as u8, p[2] as u8, p[3] as u8,
        ]));
        let slot = ((key as u32).wrapping_mul(0x9E37_79B1) >> 16) as usize;
        if self.cache[slot].0 == key {
            return self.cache[slot].1 as usize;
        }
        let s: i32 = p.iter().sum();
        let n = self.sorted.len();
        let start = self.sums.partition_point(|&x| x < s);
        let (mut down, mut up) = (start.checked_sub(1), start);
        let mut best = 0usize;
        let mut best_d = i64::MAX;
        loop {
            let gap_down = down.map(|i| s - self.sums[i]);
            let gap_up = (up < n).then(|| self.sums[up] - s);
            let take_down = match (gap_down, gap_up) {
                (None, None) => break,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (Some(a), Some(b)) => a <= b,
            };
            let (i, gap) = if take_down {
                let i = down.unwrap_or(0);
                down = i.checked_sub(1);
                (i, gap_down.unwrap_or(0))
            } else {
                up += 1;
                (up - 1, gap_up.unwrap_or(0))
            };
            let gap = i64::from(gap);
            if gap * gap >= best_d.saturating_mul(4) {
                break;
            }
            let (c, index) = self.sorted[i];
            let d: i64 = (0..4)
                .map(|k| i64::from(p[k] - i32::from(c[k])).pow(2))
                .sum();
            if d < best_d {
                best_d = d;
                best = index as usize;
            }
        }
        self.cache[slot] = (key, best as u8);
        best
    }
}

/// Floyd-Steinberg with error scaled by `strength`, rows top to bottom, left to right. A fully transparent pixel
/// is given the transparent entry outright, never the nearest colour to it with the neighbours' error added: that
/// search could land on a visible entry and make a hole in a cut-out show.
fn remap(rgba: &[u8], width: usize, height: usize, palette: &[[u8; 4]], strength: f32) -> Vec<u8> {
    let mut nearest = Nearest::new(palette);
    let transparent = palette.iter().position(|c| c[3] == 0).map(|i| i as u8);
    let mut indices = vec![0u8; width * height];
    if strength <= 0.0 {
        for (i, p) in rgba.as_chunks::<4>().0.iter().enumerate() {
            indices[i] = match transparent {
                Some(t) if p[3] == 0 => t,
                _ => nearest.of([
                    i32::from(p[0]),
                    i32::from(p[1]),
                    i32::from(p[2]),
                    i32::from(p[3]),
                ]) as u8,
            };
        }
        return indices;
    }
    // Errors are kept in sixteenths, two rows at a time: 2 x (width + 2) x 16 bytes, which `MAX_SIDE` holds to
    // about half a megabyte however the pixels are shaped (a 20,000,000 x 1 picture is refused at the decoder).
    let scale = (strength * 16.0).round() as i32;
    let mut this_row = vec![[0i32; 4]; width + 2];
    let mut next_row = vec![[0i32; 4]; width + 2];
    for y in 0..height {
        next_row.iter_mut().for_each(|e| *e = [0; 4]);
        for x in 0..width {
            let i = y * width + x;
            let src = &rgba[i * 4..i * 4 + 4];
            if let (Some(t), 0) = (transparent, src[3]) {
                // Transparent pixels neither take nor give error.
                indices[i] = t;
                continue;
            }
            let mut p = [0i32; 4];
            for k in 0..4 {
                p[k] = (i32::from(src[k]) + this_row[x + 1][k] / 256).clamp(0, 255);
            }
            let n = nearest.of(p);
            indices[i] = n as u8;
            let c = palette[n];
            // A pixel that came out transparent gives no error either: a fringe around a cut-out is the ugliest
            // artefact.
            if c[3] == 0 {
                continue;
            }
            for k in 0..4 {
                let e = (p[k] - i32::from(c[k])) * scale;
                this_row[x + 2][k] += e * 7;
                next_row[x][k] += e * 3;
                next_row[x + 1][k] += e * 5;
                next_row[x + 2][k] += e;
            }
        }
        std::mem::swap(&mut this_row, &mut next_row);
    }
    indices
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::*;

    fn expand(q: &Quantized) -> Image {
        Image::new(
            q.width,
            q.height,
            q.indices
                .iter()
                .flat_map(|&i| q.palette[i as usize])
                .collect(),
        )
        .unwrap()
    }

    #[test]
    fn a_gradient_gets_256_colours_and_stays_close() {
        let img = gradient(200, 150, true);
        for strength in [0.0, 0.5, 1.0] {
            let q = quantize(&img, strength);
            assert!(q.palette.len() <= 256 && !q.palette.is_empty());
            assert_eq!(q.indices.len(), 200 * 150);
            assert!(q.indices.iter().all(|&i| (i as usize) < q.palette.len()));
            let p = psnr(&img, &expand(&q));
            assert!(p > 30.0, "strength {strength}: {p} dB");
        }
    }

    #[test]
    fn transparent_pixels_stay_transparent_and_come_first() {
        let mut img = gradient(64, 64, false);
        for p in img.rgba.as_chunks_mut::<4>().0.iter_mut().take(64 * 10) {
            *p = [200, 10, 10, 0];
        }
        let q = quantize(&img, 1.0);
        assert_eq!(q.palette[0], [0, 0, 0, 0]);
        assert!(q.palette.iter().skip(1).all(|c| c[3] != 0));
        assert!(q.indices[..64 * 10].iter().all(|&i| i == 0));
        assert!(q.indices[64 * 10..].iter().all(|&i| i != 0));
    }

    /// Regression: the nearest colour was chosen with the neighbours' error added before a transparent pixel was
    /// recognised, so dithering next to a cut-out turned 33 of `icon.png`'s transparent pixels visible.
    #[test]
    fn every_transparent_pixel_gets_the_transparent_entry_whatever_the_dither() {
        // Bright, varied colour right beside single transparent pixels, so the error pushed into them is large.
        let (w, h) = (64u32, 64u32);
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let a = if (x * 7 + y * 3) % 5 == 0 { 0 } else { 255 };
                rgba.extend_from_slice(&[(x * 4) as u8, (y * 4) as u8, ((x ^ y) * 4) as u8, a]);
            }
        }
        let img = Image::new(w, h, rgba).unwrap();
        for strength in [0.0, 0.5, 1.0] {
            let q = quantize(&img, strength);
            for (p, &i) in img.pixels().zip(&q.indices) {
                if p[3] == 0 {
                    assert_eq!(q.palette[i as usize], [0, 0, 0, 0], "strength {strength}");
                }
            }
        }
    }

    #[test]
    fn the_pruned_search_agrees_with_brute_force() {
        let mut seed = 0x2545_F491u32;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let palette: Vec<[u8; 4]> = (0..256).map(|_| next().to_le_bytes()).collect();
        let mut n = Nearest::new(&palette);
        for _ in 0..5_000 {
            let p = next().to_le_bytes().map(i32::from);
            let got = n.of(p);
            let brute: i64 = (0..4)
                .map(|k| i64::from(p[k] - i32::from(palette[got][k])).pow(2))
                .sum();
            let best = palette
                .iter()
                .map(|c| {
                    (0..4)
                        .map(|k| i64::from(p[k] - i32::from(c[k])).pow(2))
                        .sum::<i64>()
                })
                .min()
                .unwrap();
            assert_eq!(brute, best, "{p:?}");
            assert_eq!(n.of(p), got, "the cache answers the same");
        }
        let greys: Vec<[u8; 4]> = (0..=255u8).map(|i| [i, i, i, 255]).collect();
        let mut n = Nearest::new(&greys);
        assert_eq!(n.of([255, 255, 255, 255]), 255);
        assert_eq!(n.of([254, 254, 254, 255]), 254);
        assert_eq!(n.of([0, 0, 0, 255]), 0);
    }
}

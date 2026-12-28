use super::{crop, resize, Image};

/// Match a crop of the whole resized original, including the filter's neighbours.
pub(super) fn original(
    mut source: Image,
    (width, height): (u32, u32),
    x: u32,
    y: u32,
    w: u32,
    h: u32,
) -> Image {
    if (source.width, source.height) == (width, height) {
        return crop(&source, x, y, w, h);
    }
    let full = |image: &Image| crop(&resize::to(image, width, height), x, y, w, h);
    if !source.width.is_multiple_of(width) || !source.height.is_multiple_of(height) {
        return full(&source);
    }

    // image's Lanczos3 reaches three output pixels either side of each centre. With integral
    // ratios and sides <= MAX_SIDE, translating (i + 0.5) * ratio by whole source pixels is
    // exact in f32. Both passes then use the same samples, weights and rounding as the full grid.
    let (left, top) = (x.saturating_sub(3), y.saturating_sub(3));
    let cols = (x + w + 3).min(width) - left;
    let rows = (y + h + 3).min(height) - top;
    if (cols, rows) == (width, height) {
        return full(&source);
    }

    let (dx, dy) = (source.width / width, source.height / height);
    let stride = (cols * dx * 4) as usize;
    let ranges = (top * dy..(top + rows) * dy).map(|row| {
        let start = ((row * source.width + left * dx) * 4) as usize;
        start..start + stride
    });
    // resize::to uses 16-bit premultiplied colours if there's transparency anywhere.
    // Even an opaque patch must keep that precision when the only transparency is outside it.
    if !source.is_opaque()
        && ranges.clone().all(|r| {
            source.rgba[r]
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[3] == 255)
        })
    {
        return full(&source);
    }

    // Reuse the decoded buffer. Each destination starts at or before its source.
    for (i, range) in ranges.enumerate() {
        source.rgba.copy_within(range, i * stride);
    }
    source.width = cols * dx;
    source.height = rows * dy;
    source.rgba.truncate(stride * source.height as usize);
    crop(&resize::to(&source, cols, rows), x - left, y - top, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::fixtures::{exif_with_orientation, png_chunk, with_chunks_after_ihdr};
    use crate::testing::{gradient, png_of};
    use crate::view::{busiest, compare, shown, BETWEEN};
    use crate::{decode, probe, MAX_SIDE};

    #[test]
    fn matches_whole_picture_sampling_at_edges_and_interior() {
        for (w, h, dx, dy) in [
            (21, 19, 2, 2),
            (17, 15, 3, 5),
            (1, 23, 1, 6),
            (23, 1, 7, 1),
            (19, 17, 1, 2),
            (11, 9, 23, 13),
            (MAX_SIDE / 2, 1, 2, 1),
        ] {
            for alpha in 0..3 {
                let mut source = gradient(w * dx, h * dy, alpha == 1);
                if alpha != 0 {
                    source.rgba[3] = 0;
                }
                let whole = resize::to(&source, w, h);
                for (width, height) in [(1, 1), (w.min(5), h.min(3))] {
                    for x in [0, (w - width) / 2, w - width] {
                        for y in [0, (h - height) / 2, h - height] {
                            assert_eq!(
                                original(source.clone(), (w, h), x, y, width, height),
                                crop(&whole, x, y, width, height)
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn rounded_sizes_and_enlargements_keep_the_full_grid() {
        let source = gradient(74, 51, true);
        for (w, h) in [(37, 26), (37, 25), (36, 17), (75, 52), (2, 3)] {
            let whole = resize::to(&source, w, h);
            assert_eq!(
                original(source.clone(), (w, h), 1, 1, 1, 2),
                crop(&whole, 1, 1, 1, 2)
            );
        }
    }

    #[test]
    fn comparison_uses_both_orientations_and_decodes_both_inputs() {
        let oriented = |source: Image, turn| {
            let tag = png_chunk(b"eXIf", &exif_with_orientation(turn));
            with_chunks_after_ihdr(&png_of(&source), &[tag])
        };
        let after = oriented(gradient(29, 17, true), 3);
        let result = shown(&after).unwrap();
        let (x, y) = busiest(&result, 5, 3);
        for turn in 1..=8 {
            let (w, h) = if turn < 5 { (58, 34) } else { (34, 58) };
            let before = oriented(gradient(w, h, true), turn);
            let full = resize::to(&shown(&before).unwrap(), 29, 17);
            let preview = decode(&compare(&before, &after, 5, 3).unwrap())
                .unwrap()
                .image;
            assert_eq!((preview.width, preview.height), (10 + BETWEEN, 3));
            assert_eq!(crop(&preview, 0, 0, 5, 3), crop(&full, x, y, 5, 3));
            assert_eq!(
                crop(&preview, 5 + BETWEEN, 0, 5, 3),
                crop(&result, x, y, 5, 3)
            );
            assert!(crop(&preview, 5, 0, BETWEEN, 3)
                .rgba
                .iter()
                .all(|&v| v == 0));
        }
        let before = oriented(gradient(58, 34, false), 1);
        let truncated = |bytes: &[u8]| bytes[..bytes.len() / 2].to_vec();
        assert!(probe(&truncated(&before)).is_ok() && probe(&truncated(&after)).is_ok());
        assert!(compare(&truncated(&before), &after, 5, 3).is_err());
        assert!(compare(&before, &truncated(&after), 5, 3).is_err());
    }
}

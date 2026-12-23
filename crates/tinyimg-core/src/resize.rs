//! Fewer pixels: Lanczos resampling, with the colour weighted by its alpha so that what lies hidden under transparent
//! pixels does not bleed into the edge beside them.

use image::imageops::{resize, FilterType};
use image::{ImageBuffer, Rgba};

use crate::Image;

/// `image` with its longer side `side` pixels long, or `None` when it is that small already.
pub fn within(image: &Image, side: u32) -> Option<Image> {
    let long = image.width.max(image.height);
    let side = side.max(1);
    if long <= side {
        return None;
    }
    let scaled = |v: u32| {
        let half = u64::from(long) / 2;
        (((u64::from(v) * u64::from(side) + half) / u64::from(long)) as u32).max(1)
    };
    Some(to(image, scaled(image.width), scaled(image.height)))
}

/// `image` as `width` by `height` pixels.
pub fn to(image: &Image, width: u32, height: u32) -> Image {
    let filter = FilterType::Lanczos3;
    let rgba = if image.is_opaque() {
        let from = ImageBuffer::<Rgba<u8>, &[u8]>::from_raw(image.width, image.height, &image.rgba);
        resize(&from.expect("four bytes a pixel"), width, height, filter).into_raw()
    } else {
        // 16 bits hold a colour times its alpha exactly.
        let weighted: Vec<u16> = image
            .pixels()
            .flat_map(|[r, g, b, a]| {
                let by = |c: u8| u16::from(c) * u16::from(a);
                [by(r), by(g), by(b), u16::from(a) * 255]
            })
            .collect();
        let from = ImageBuffer::<Rgba<u16>, _>::from_raw(image.width, image.height, weighted);
        let small = resize(&from.expect("four numbers a pixel"), width, height, filter);
        small
            .pixels()
            .flat_map(|p| {
                let a = u32::from(p[3]);
                let of = |c: u16| {
                    (u32::from(c) * 255 + a / 2)
                        .checked_div(a)
                        .unwrap_or(0)
                        .min(255) as u8
                };
                [
                    of(p[0]),
                    of(p[1]),
                    of(p[2]),
                    ((a + 127) / 255).min(255) as u8,
                ]
            })
            .collect()
    };
    Image {
        width,
        height,
        rgba,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::*;

    #[test]
    fn the_longer_side_is_the_one_asked_for_and_the_shape_stays() {
        let g = gradient(300, 200, false);
        let small = within(&g, 150).unwrap();
        assert_eq!((small.width, small.height), (150, 100));
        assert_eq!(small.rgba.len(), 150 * 100 * 4);
        assert!(small.is_opaque());
        assert!(psnr(&small, &gradient(150, 100, false)) > 35.0);
        assert_eq!(within(&g, 300), None);
        let line = within(&gradient(2000, 1, false), 100).unwrap();
        assert_eq!((line.width, line.height), (100, 1), "never no pixel at all");
    }

    #[test]
    fn a_hidden_colour_does_not_bleed_into_the_edge() {
        // Red beside transparent green.
        let pixels = (0..64 * 64).flat_map(|i| {
            if i % 64 < 33 {
                [255, 0, 0, 255]
            } else {
                [0, 255, 0, 0]
            }
        });
        let small = within(&Image::new(64, 64, pixels.collect()).unwrap(), 16).unwrap();
        for p in small.pixels().filter(|p| p[3] > 0) {
            assert!(p[0] > 250 && p[1] < 5, "{p:?}");
        }
        assert!(small.pixels().any(|p| p[3] == 0) && small.pixels().any(|p| p[3] == 255));
    }
}

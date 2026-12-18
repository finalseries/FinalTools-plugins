//! WebP out: `image-webp`'s lossless encoder, in the narrowest colour type that holds the picture. There is no
//! lossy WebP encoder in pure Rust, so a lossy WebP comes back larger and is reported as already small.

use image_webp::ColorType;

use crate::{Error, Image};

pub fn encode(image: &Image) -> Result<Vec<u8>, Error> {
    let opaque = image.is_opaque();
    let grey = image.is_grey();
    let (data, colour): (Vec<u8>, ColorType) = match (grey, opaque) {
        (true, true) => (image.rgba.as_chunks::<4>().0.iter().map(|p| p[0]).collect(), ColorType::L8),
        (true, false) => (image.rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[3]]).collect(), ColorType::La8),
        (false, true) => (image.rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect(), ColorType::Rgb8),
        (false, false) => (image.rgba.clone(), ColorType::Rgba8),
    };
    let mut out = Vec::new();
    image_webp::WebPEncoder::new(&mut out).encode(&data, image.width, image.height, colour).map_err(|e| Error::Encode(e.to_string()))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::*;
    use crate::decode;

    #[test]
    fn every_colour_type_round_trips_exactly() {
        for img in [grey(40, 30), gradient(40, 30, false), gradient(40, 30, true), {
            let mut g = grey(40, 30);
            g.rgba[3] = 9;
            g
        }] {
            let bytes = encode(&img).unwrap();
            assert_eq!(decode(&bytes).unwrap().image, img);
        }
    }
}

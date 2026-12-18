//! JPEG out: `image`'s baseline encoder at the chosen quality, one component for a grey picture, three otherwise.
//! Alpha has no place in a JPEG and is dropped.

use image::ExtendedColorType;

use crate::{Error, Image};

pub fn encode(image: &Image, quality: u8) -> Result<Vec<u8>, Error> {
    let quality = quality.clamp(1, 100);
    let mut out = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    let result = if image.is_grey() {
        let grey: Vec<u8> = image.rgba.as_chunks::<4>().0.iter().map(|p| p[0]).collect();
        encoder.encode(&grey, image.width, image.height, ExtendedColorType::L8)
    } else {
        let rgb: Vec<u8> = image.rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
        encoder.encode(&rgb, image.width, image.height, ExtendedColorType::Rgb8)
    };
    result.map_err(|e| Error::Encode(e.to_string()))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::*;
    use crate::{decode, Format};

    #[test]
    fn grey_pictures_take_one_component() {
        let g = grey(64, 48);
        let one = encode(&g, 85).unwrap();
        let three = {
            let mut colour = g.clone();
            colour.rgba[0] = 7;
            encode(&colour, 85).unwrap()
        };
        assert!(one.len() < three.len(), "{} < {}", one.len(), three.len());
        let d = decode(&one).unwrap();
        assert_eq!(d.format, Format::Jpeg);
        assert!(psnr(&g, &d.image) > 25.0, "a noisy pattern at quality 85: {}", psnr(&g, &d.image));
    }
}

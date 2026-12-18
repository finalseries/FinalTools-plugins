//! WebP out: `image-webp`'s lossless encoder, in the narrowest colour type that holds the picture (three channels
//! at least under an ICC profile), with the ICC profile, EXIF and XMP written back. There is no lossy WebP encoder
//! in pure Rust, so a lossy WebP comes back larger and is reported as already small.

use image_webp::ColorType;

use crate::{Error, Image, Metadata};

pub fn encode(image: &Image, meta: &Metadata) -> Result<Vec<u8>, Error> {
    let opaque = image.is_opaque();
    let grey = image.is_grey() && meta.icc.is_none();
    let (data, colour): (Vec<u8>, ColorType) = match (grey, opaque) {
        (true, true) => (image.rgba.as_chunks::<4>().0.iter().map(|p| p[0]).collect(), ColorType::L8),
        (true, false) => (image.rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[3]]).collect(), ColorType::La8),
        (false, true) => (image.rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect(), ColorType::Rgb8),
        (false, false) => (image.rgba.clone(), ColorType::Rgba8),
    };
    let mut out = Vec::new();
    let mut encoder = image_webp::WebPEncoder::new(&mut out);
    if let Some(icc) = &meta.icc {
        encoder.set_icc_profile(icc.clone());
    }
    if let Some(exif) = &meta.exif {
        encoder.set_exif_metadata(exif.clone());
    }
    if let Some(xmp) = &meta.xmp {
        encoder.set_xmp_metadata(xmp.clone());
    }
    encoder.encode(&data, image.width, image.height, colour).map_err(|e| Error::Encode(e.to_string()))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode;
    use crate::decode::fixtures::*;
    use crate::testing::*;

    #[test]
    fn every_colour_type_round_trips_exactly() {
        for img in [grey(40, 30), gradient(40, 30, false), gradient(40, 30, true), with_hidden_colour(40, 30), {
            let mut g = grey(40, 30);
            g.rgba[3] = 9;
            g
        }] {
            let bytes = encode(&img, &Metadata::default()).unwrap();
            assert_eq!(decode(&bytes).unwrap().image, img, "hidden colours under alpha 0 included");
        }
    }

    /// Regression: ICCP, EXIF and XMP used to be dropped.
    #[test]
    fn metadata_comes_out_as_it_went_in() {
        let img = gradient(40, 30, true);
        let before = decode(&webp_with_metadata(&img)).unwrap();
        let after = decode(&encode(&before.image, &before.meta).unwrap()).unwrap();
        assert_eq!(after.meta, before.meta);
        assert_eq!(after.image, img);
    }
}

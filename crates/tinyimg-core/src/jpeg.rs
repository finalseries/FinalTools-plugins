//! JPEG out: `image`'s baseline encoder at the chosen quality, one component for a grey picture, three otherwise,
//! with the EXIF and the ICC profile written back as APP1 and APP2. The profile decides the components where there
//! is one: three under an `RGB ` profile even for grey pixels, one under a `GRAY` profile, and a profile for
//! anything else (a CMYK JPEG's, whose pixels the decoder turned into RGB) refuses the file. Alpha has no place in a JPEG and is dropped. XMP and IPTC are not carried: they describe the
//! picture and do not change how it is shown, and the encoder has no place for them.

use image::{ExtendedColorType, ImageEncoder};

use crate::decode::Channels;
use crate::{Error, Image, Metadata, Unsupported};

pub fn encode(image: &Image, quality: u8, meta: &Metadata) -> Result<Vec<u8>, Error> {
    let grey = match meta.channels()? {
        Channels::Any => image.is_grey(),
        Channels::Grey if image.is_grey() => true,
        Channels::Grey => return Err(Error::Unsupported(Unsupported::ColourMetadata)),
        Channels::Colour => false,
    };
    let quality = quality.clamp(1, 100);
    let mut out = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    if let Some(icc) = &meta.icc {
        encoder.set_icc_profile(icc.clone()).map_err(|e| Error::Encode(e.to_string()))?;
    }
    if let Some(exif) = &meta.exif {
        encoder.set_exif_metadata(exif.clone()).map_err(|e| Error::Encode(e.to_string()))?;
    }
    let result = if grey {
        let grey: Vec<u8> = image.rgba.as_chunks::<4>().0.iter().map(|p| p[0]).collect();
        encoder.write_image(&grey, image.width, image.height, ExtendedColorType::L8)
    } else {
        let rgb: Vec<u8> = image.rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
        encoder.write_image(&rgb, image.width, image.height, ExtendedColorType::Rgb8)
    };
    result.map_err(|e| Error::Encode(e.to_string()))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::fixtures::*;
    use crate::testing::*;
    use crate::{compress, decode, Format, Options, Outcome};

    #[test]
    fn grey_pictures_take_one_component() {
        let g = grey(64, 48);
        let one = encode(&g, 85, &Metadata::default()).unwrap();
        let three = {
            let mut colour = g.clone();
            colour.rgba[0] = 7;
            encode(&colour, 85, &Metadata::default()).unwrap()
        };
        assert!(one.len() < three.len(), "{} < {}", one.len(), three.len());
        let d = decode(&one).unwrap();
        assert_eq!(d.format, Format::Jpeg);
        assert!(psnr(&g, &d.image) > 25.0, "a noisy pattern at quality 85: {}", psnr(&g, &d.image));
        let with_icc = encode(&g, 85, &Metadata { icc: Some(fake_icc()), ..Metadata::default() }).unwrap();
        assert!(with_icc.len() > one.len() + fake_icc().len(), "three components and the profile");
    }

    /// Regression: a JPEG with an EXIF orientation came out turned on its side, its EXIF and ICC profile gone.
    #[test]
    fn exif_orientation_and_icc_profile_survive_the_re_encode() {
        let input = jpeg_with_exif_and_icc(6);
        let before = decode(&input).unwrap();
        let bytes = encode(&before.image, 90, &before.meta).unwrap();
        let after = decode(&bytes).unwrap();
        assert_eq!((after.image.width, after.image.height), (4, 2), "stored the same way round");
        assert_eq!(after.meta.exif, before.meta.exif, "the orientation tag is still there for the viewer");
        assert_eq!(after.meta.icc, before.meta.icc);
        // And through `compress`, which is what the plug-in calls.
        let mut big = jpeg_with_exif_and_icc(3);
        // Pad the input with a comment segment so a re-encode at quality 50 is smaller than it.
        let comment = vec![b'x'; 4000];
        let mut com = vec![0xFF, 0xFE];
        com.extend_from_slice(&((comment.len() + 2) as u16).to_be_bytes());
        com.extend_from_slice(&comment);
        big.splice(2..2, com);
        let out = compress(&big, &Options { quality: 50, ..Options::default() }).unwrap();
        let Outcome::Shrunk { bytes, .. } = out else { panic!("{out:?}") };
        assert_eq!(decode(&bytes).unwrap().meta.exif.as_deref(), Some(&exif_with_orientation(3)[..]));
    }

    /// Regression companion: a profile is for the components it names. A CMYK profile, whose pixels became RGB in
    /// the decoder, refuses the file rather than going out on pixels it does not describe.
    #[test]
    fn the_profile_decides_the_components() {
        let g = grey(32, 32);
        let components = |bytes: &[u8]| {
            let at = bytes.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
            bytes[at + 9]
        };
        let with = |space: &[u8; 4]| Metadata { icc: Some(icc_for(space)), ..Metadata::default() };
        assert_eq!(components(&encode(&g, 80, &Metadata::default()).unwrap()), 1);
        assert_eq!(components(&encode(&g, 80, &with(b"GRAY")).unwrap()), 1);
        assert_eq!(components(&encode(&g, 80, &with(b"RGB ")).unwrap()), 3);
        assert_eq!(encode(&g, 80, &with(b"CMYK")), Err(Error::Unsupported(Unsupported::ColourMetadata)));
        assert_eq!(encode(&gradient(8, 8, false), 80, &with(b"GRAY")), Err(Error::Unsupported(Unsupported::ColourMetadata)));
        let back = decode(&encode(&g, 80, &with(b"GRAY")).unwrap()).unwrap();
        assert_eq!(back.meta.icc, Some(icc_for(b"GRAY")));
    }
}

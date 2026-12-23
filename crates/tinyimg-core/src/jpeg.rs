//! JPEG out: baseline, with Huffman tables made for the picture, which take about a fifth off the size at the same pixels.
//! One component for a grey picture, three otherwise, with the EXIF and the ICC profile written back as APP1 and APP2. The
//! profile decides the components where there is one: three under an `RGB ` profile even for grey pixels, one under a
//! `GRAY` profile, and a profile for anything else (a CMYK JPEG's, whose pixels the decoder turned into RGB) refuses the
//! file. Alpha has no place in a JPEG and is dropped. XMP and IPTC are not carried: they describe the picture and do not
//! change how it is shown.
//!
//! Colour is stored at half the size when it was so in the original, where nothing is lost by it, or when asked for.
//! Progressive scans are not used: with this encoder they came out larger in every picture tried.

use jpeg_encoder::{ChromaSubsamplingMethod, ColorType, Encoder, EncodingError, SamplingFactor};

use crate::decode::Channels;
use crate::{Error, Image, Metadata, Unsupported};

pub fn encode(
    image: &Image,
    quality: u8,
    half_colour: bool,
    meta: &Metadata,
) -> Result<Vec<u8>, Error> {
    let grey = match meta.channels()? {
        Channels::Any => image.is_grey(),
        Channels::Grey if image.is_grey() => true,
        Channels::Grey => return Err(Error::Unsupported(Unsupported::ColourMetadata)),
        Channels::Colour => false,
    };
    let said = |e: EncodingError| Error::Encode(e.to_string());
    let side = |n: u32| u16::try_from(n).map_err(|_| Error::Encode("too large for a JPEG".into()));
    let (width, height) = (side(image.width)?, side(image.height)?);
    let mut out = Vec::new();
    let mut encoder = Encoder::new(&mut out, quality.clamp(1, 100));
    encoder.set_optimized_huffman_tables(true);
    encoder.set_chroma_subsampling_method(ChromaSubsamplingMethod::Average);
    encoder.set_sampling_factor(if !grey && (half_colour || meta.half_colour) {
        SamplingFactor::R_4_2_0
    } else {
        SamplingFactor::R_4_4_4
    });
    if let Some(exif) = &meta.exif {
        encoder.add_exif_metadata(exif).map_err(said)?;
    }
    if let Some(icc) = &meta.icc {
        encoder.add_icc_profile(icc).map_err(said)?;
    }
    let pixels = image.rgba.as_chunks::<4>().0.iter();
    if grey {
        let grey: Vec<u8> = pixels.map(|p| p[0]).collect();
        encoder.encode(&grey, width, height, ColorType::Luma)
    } else {
        let rgb: Vec<u8> = pixels.flat_map(|p| [p[0], p[1], p[2]]).collect();
        encoder.encode(&rgb, width, height, ColorType::Rgb)
    }
    .map_err(said)?;
    Ok(out)
}

/// Whether the file stores its colour at half the width and half the height, by its frame header.
pub fn has_half_colour(bytes: &[u8]) -> bool {
    let mut at = 2;
    while let Some(&[0xFF, marker, high, low]) = bytes.get(at..at + 4) {
        if marker == 0xFF {
            // Fill before a marker.
            at += 1;
            continue;
        }
        let length = usize::from(u16::from_be_bytes([high, low]));
        // A frame, which is every SOF but DHT, JPG and DAC in the same range.
        if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let factor = |n: usize| bytes.get(at + 11 + 3 * n).copied();
            let three = bytes.get(at + 9) == Some(&3);
            return three
                && [factor(0), factor(1), factor(2)] == [Some(0x22), Some(0x11), Some(0x11)];
        }
        if marker == 0xDA {
            return false;
        }
        at += 2 + length;
    }
    false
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
        let one = encode(&g, 85, false, &Metadata::default()).unwrap();
        let three = {
            let mut colour = g.clone();
            colour.rgba[0] = 7;
            encode(&colour, 85, false, &Metadata::default()).unwrap()
        };
        assert!(one.len() < three.len(), "{} < {}", one.len(), three.len());
        let d = decode(&one).unwrap();
        assert_eq!(d.format, Format::Jpeg);
        assert!(
            psnr(&g, &d.image) > 25.0,
            "a noisy pattern at quality 85: {}",
            psnr(&g, &d.image)
        );
        let with_icc = encode(
            &g,
            85,
            false,
            &Metadata {
                icc: Some(fake_icc()),
                ..Metadata::default()
            },
        )
        .unwrap();
        assert!(
            with_icc.len() > one.len() + fake_icc().len(),
            "three components and the profile"
        );
    }

    /// Regression: a JPEG with an EXIF orientation came out turned on its side, its EXIF and ICC profile gone.
    #[test]
    fn exif_orientation_and_icc_profile_survive_the_re_encode() {
        let input = jpeg_with_exif_and_icc(6);
        let before = decode(&input).unwrap();
        let bytes = encode(&before.image, 90, false, &before.meta).unwrap();
        let after = decode(&bytes).unwrap();
        assert_eq!(
            (after.image.width, after.image.height),
            (4, 2),
            "stored the same way round"
        );
        assert_eq!(
            after.meta.exif, before.meta.exif,
            "the orientation tag is still there for the viewer"
        );
        assert_eq!(after.meta.icc, before.meta.icc);
        // And through `compress`, which is what the plug-in calls.
        let mut big = jpeg_with_exif_and_icc(3);
        // Pad the input with a comment segment so a re-encode at quality 50 is smaller than it.
        let comment = vec![b'x'; 4000];
        let mut com = vec![0xFF, 0xFE];
        com.extend_from_slice(&((comment.len() + 2) as u16).to_be_bytes());
        com.extend_from_slice(&comment);
        big.splice(2..2, com);
        let out = compress(
            &big,
            &Options {
                quality: 50,
                ..Options::default()
            },
        )
        .unwrap();
        let Outcome::Shrunk { bytes, .. } = out else {
            panic!("{out:?}")
        };
        assert_eq!(
            decode(&bytes).unwrap().meta.exif.as_deref(),
            Some(&exif_with_orientation(3)[..])
        );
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
        let with = |space: &[u8; 4]| Metadata {
            icc: Some(icc_for(space)),
            ..Metadata::default()
        };
        assert_eq!(
            components(&encode(&g, 80, false, &Metadata::default()).unwrap()),
            1
        );
        assert_eq!(
            components(&encode(&g, 80, false, &with(b"GRAY")).unwrap()),
            1
        );
        assert_eq!(
            components(&encode(&g, 80, false, &with(b"RGB ")).unwrap()),
            3
        );
        assert_eq!(
            encode(&g, 80, false, &with(b"CMYK")),
            Err(Error::Unsupported(Unsupported::ColourMetadata))
        );
        assert_eq!(
            encode(&gradient(8, 8, false), 80, false, &with(b"GRAY")),
            Err(Error::Unsupported(Unsupported::ColourMetadata))
        );
        let back = decode(&encode(&g, 80, false, &with(b"GRAY")).unwrap()).unwrap();
        assert_eq!(back.meta.icc, Some(icc_for(b"GRAY")));
    }

    /// The colour of a picture that had it at half the size stays so; one that had it whole keeps it, unless asked.
    #[test]
    fn colour_is_as_fine_as_it_was() {
        let picture = gradient(64, 48, false);
        let plain = Metadata::default();
        let whole = encode(&picture, 80, false, &plain).unwrap();
        let half = encode(&picture, 80, true, &plain).unwrap();
        assert!(!has_half_colour(&whole) && has_half_colour(&half));
        assert!(half.len() < whole.len());
        for (input, expected) in [(&whole, false), (&half, true)] {
            let d = decode(input).unwrap();
            assert_eq!(d.meta.half_colour, expected);
            let again = encode(&d.image, 70, false, &d.meta).unwrap();
            assert_eq!(has_half_colour(&again), expected);
            assert!(crate::check_complete(&again).is_ok());
        }
        let g = encode(&grey(64, 48), 80, true, &plain).unwrap();
        assert!(!has_half_colour(&g), "a grey picture has none");
        for cut in 0..40 {
            has_half_colour(&half[..cut]);
        }
        assert!(!has_half_colour(b"\xFF\xD8\xFF\xE0\0\0\xFF"));
    }

    /// The tables are the picture's own: at the same pixels the file is smaller than with the standard ones.
    #[test]
    fn the_tables_are_made_for_the_picture() {
        let picture = gradient(256, 192, false);
        let rgb: Vec<u8> = picture
            .rgba
            .chunks(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        let mut standard = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut standard, 80)
            .encode(&rgb, 256, 192, image::ExtendedColorType::Rgb8)
            .unwrap();
        let own = encode(&picture, 80, false, &Metadata::default()).unwrap();
        assert!(
            own.len() < standard.len(),
            "{} < {}",
            own.len(),
            standard.len()
        );
        let far = |bytes: &[u8]| psnr(&picture, &decode(bytes).unwrap().image);
        assert!(
            far(&own) > far(&standard) - 0.3,
            "{} {}",
            far(&own),
            far(&standard)
        );
    }
}

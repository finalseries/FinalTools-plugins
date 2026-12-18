//! Whether a file is whole, by its own structure, before it is decoded. The decoders here are lenient on purpose
//! (a JPEG cut off half way still decodes, its missing rows filled in), which is right for a person's own file and
//! wrong for one that came over the network: there a short body is a failed transfer, not a picture. So:
//!
//! - PNG: every chunk lies inside the file with a correct CRC-32, and the file ends with `IEND`, nothing after it.
//! - JPEG: the segments from `SOI` follow one another with their lengths inside the file, the file ends with `EOI`,
//!   nothing after it, and every scan's Huffman codes are read through to its last block, every coefficient sent
//!   (the [`jpeg_scans`] module): ending a cut-off file with `EOI` does not make it whole.
//! - WebP: the RIFF length is the file's length less eight, and the chunks inside it fill it exactly.
//!
//! and then the whole file decodes.

mod jpeg_scans;

use crate::decode::sniff;
use crate::{Error, Format};

/// `Ok` when `bytes` is a whole PNG, JPEG or WebP by the rules above and decodes; the reason otherwise.
pub fn check_complete(bytes: &[u8]) -> Result<(), Error> {
    match sniff(bytes).ok_or(Error::Unrecognised)? {
        Format::Png => png(bytes),
        Format::Jpeg => jpeg_scans::check(bytes),
        Format::WebP => webp(bytes),
    }
    .map_err(|why| Error::Decode(why.into()))?;
    crate::decode(bytes).map(|_| ())
}

fn u32_be(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn u32_le(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// CRC-32 as PNG and zip use it (reflected polynomial `0xEDB88320`), bitwise.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

fn png(bytes: &[u8]) -> Result<(), &'static str> {
    let mut at = 8;
    loop {
        let len = u32_be(bytes, at).ok_or("PNG cut off between chunks")? as usize;
        let end = at.checked_add(12).and_then(|n| n.checked_add(len)).filter(|&e| e <= bytes.len()).ok_or("PNG chunk cut off")?;
        let crc = u32_be(bytes, end - 4).ok_or("PNG chunk cut off")?;
        if crc32(&bytes[at + 4..end - 4]) != crc {
            return Err("PNG chunk CRC does not match");
        }
        if &bytes[at + 4..at + 8] == b"IEND" {
            return if end == bytes.len() { Ok(()) } else { Err("bytes after IEND") };
        }
        at = end;
    }
}

fn webp(bytes: &[u8]) -> Result<(), &'static str> {
    let riff = u32_le(bytes, 4).ok_or("WebP cut off")? as usize;
    if riff.checked_add(8) != Some(bytes.len()) {
        return Err("WebP RIFF length is not the file's");
    }
    let mut at = 12;
    while at < bytes.len() {
        let size = u32_le(bytes, at + 4).ok_or("WebP chunk cut off")? as usize;
        let padded = size + (size & 1);
        at = at.checked_add(8).and_then(|a| a.checked_add(padded)).filter(|&e| e <= bytes.len()).ok_or("WebP chunk cut off")?;
    }
    if at == 12 {
        return Err("WebP without chunks");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::*;

    fn testdata(name: &str) -> Vec<u8> {
        std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata").join(name)).unwrap()
    }

    #[test]
    fn whole_files_pass() {
        for name in ["photo.jpg", "screenshot.png", "icon.png", "gradient.png", "photo.webp"] {
            assert_eq!(check_complete(&testdata(name)), Ok(()), "{name}");
        }
        assert_eq!(check_complete(&png_of(&gradient(20, 10, true))), Ok(()));
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 80).encode(&[9u8; 16 * 16 * 3], 16, 16, image::ExtendedColorType::Rgb8).unwrap();
        assert_eq!(check_complete(&jpeg), Ok(()));
        // Sizes that leave partial MCUs, colour and grey, from this crate's own encoder.
        for (w, h) in [(1, 1), (17, 9), (33, 47), (250, 3)] {
            let img = gradient(w, h, false);
            for grey in [false, true] {
                let mut out = Vec::new();
                let rgb: Vec<u8> = img.rgba.as_chunks::<4>().0.iter().flat_map(|p| if grey { vec![p[1]] } else { p[..3].to_vec() }).collect();
                let colour = if grey { image::ExtendedColorType::L8 } else { image::ExtendedColorType::Rgb8 };
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 75).encode(&rgb, w, h, colour).unwrap();
                assert_eq!(check_complete(&out), Ok(()), "{w}×{h} grey {grey}");
            }
        }
    }

    /// The first `n` bytes of a JPEG with an `EOI` put after them, as a server that lost the rest might send it.
    fn closed(jpeg: &[u8], n: usize) -> Vec<u8> {
        let mut cut = jpeg[..n].to_vec();
        cut.extend_from_slice(&[0xFF, 0xD9]);
        cut
    }

    /// Regression: the first 310,000 bytes of photo.jpg with `FF D9` after them passed, and decoded to a picture
    /// whose lowest 400 rows were grey.
    #[test]
    fn a_cut_off_jpeg_closed_with_an_eoi_is_not_whole() {
        let photo = testdata("photo.jpg");
        let cut = closed(&photo, 310_000);
        assert_eq!(cut.len(), 310_002);
        assert!(crate::decode(&cut).is_ok(), "the lenient decoder takes it");
        assert_eq!(check_complete(&cut), Err(Error::Decode("JPEG scan data runs short of its blocks".into())));
        for n in [700, 2_000, 100_000, 500_000, photo.len() - 3, photo.len() - 4, photo.len() - 10] {
            assert!(check_complete(&closed(&photo, n)).is_err(), "cut at {n}");
        }
    }

    /// A progressive file (4:2:0, restart markers, DC and AC refinement scans; `testdata/generate.py`) is whole, and
    /// cut anywhere, in a scan or between two, then closed with an `EOI`, it is not.
    #[test]
    fn a_progressive_jpeg_is_read_through_every_scan() {
        let jpeg = testdata("progressive.jpg");
        assert_eq!(check_complete(&jpeg), Ok(()));
        let scans: Vec<usize> = jpeg.windows(2).enumerate().filter(|(_, w)| w == &[0xFF, 0xDA]).map(|(i, _)| i).collect();
        assert_eq!(scans.len(), 10, "Pillow's progression");
        for &at in &scans {
            assert!(check_complete(&closed(&jpeg, at)).is_err(), "cut just before the scan at {at}");
        }
        for n in (300..jpeg.len() - 2).step_by(997) {
            assert!(check_complete(&closed(&jpeg, n)).is_err(), "cut at {n}");
        }
        assert!(crate::decode(&closed(&jpeg, jpeg.len() / 2)).is_ok(), "the lenient decoder takes half of it");
    }

    /// Codes that are not in the scan's table, or that run past the end of a block, are an error in the data,
    /// though the file's segments and its length are as they should be.
    #[test]
    fn damaged_jpeg_scan_data_is_not_whole() {
        for name in ["photo.jpg", "progressive.jpg"] {
            let jpeg = testdata(name);
            let sos = jpeg.windows(2).position(|w| w == [0xFF, 0xDA]).unwrap();
            let data = sos + 2 + usize::from(u16::from_be_bytes([jpeg[sos + 2], jpeg[sos + 3]]));
            // Ones throughout a stretch: an all-ones code is never assigned (T.81 C), so a table runs out.
            let mut ones = jpeg.clone();
            for b in &mut ones[data + 40..data + 400] {
                *b = if *b == 0xFF { 0xFF } else { 0xFE };
            }
            assert!(check_complete(&ones).is_err(), "{name}: ones");
            // Bytes taken out of a scan's middle, the rest whole: the scan runs short or out of step.
            let mut shorter = jpeg.clone();
            shorter.drain(data + 100..data + 160);
            assert!(check_complete(&shorter).is_err(), "{name}: bytes taken out");
        }
    }

    /// Regression: the first 310,000 of photo.jpg's 647,603 bytes decoded, and were taken as Tinify's result.
    #[test]
    fn a_cut_off_jpeg_is_not_whole_though_it_decodes() {
        let photo = testdata("photo.jpg");
        let cut = &photo[..310_000];
        assert!(crate::decode(cut).is_ok(), "the lenient decoder takes it, which is why this check exists");
        assert!(check_complete(cut).is_err());
        assert!(check_complete(&photo[..photo.len() - 2]).is_err(), "no EOI");
        assert!(check_complete(&photo[..photo.len() - 1]).is_err(), "half an EOI");
        let mut trailing = photo.clone();
        trailing.extend_from_slice(b"junk");
        assert!(check_complete(&trailing).is_err());
        assert!(check_complete(&photo[..1000]).is_err(), "cut inside the headers");
    }

    #[test]
    fn a_cut_off_or_damaged_png_is_not_whole() {
        let png = testdata("screenshot.png");
        assert!(check_complete(&png[..png.len() - 12]).is_err(), "no IEND");
        assert!(check_complete(&png[..png.len() / 2]).is_err());
        let mut damaged = png.clone();
        let idat = damaged.windows(4).position(|w| w == b"IDAT").unwrap();
        damaged[idat + 20] ^= 1;
        assert_eq!(check_complete(&damaged), Err(Error::Decode("PNG chunk CRC does not match".into())));
        let mut trailing = png.clone();
        trailing.push(0);
        assert!(check_complete(&trailing).is_err());
    }

    #[test]
    fn a_webp_whose_riff_length_disagrees_is_not_whole() {
        let webp = testdata("photo.webp");
        assert!(check_complete(&webp[..webp.len() - 100]).is_err());
        let mut longer = webp.clone();
        longer.extend_from_slice(&[0, 0]);
        assert!(check_complete(&longer).is_err(), "bytes past the RIFF length");
        let mut lying = webp.clone();
        let riff = u32::from_le_bytes(lying[4..8].try_into().unwrap()) + 2;
        lying[4..8].copy_from_slice(&riff.to_le_bytes());
        lying.extend_from_slice(&[0, 0]);
        assert!(check_complete(&lying).is_err(), "a RIFF length that covers bytes no chunk accounts for");
        assert_eq!(check_complete(b"hello"), Err(Error::Unrecognised));
    }
}

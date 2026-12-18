//! Whether a file is whole, by its own structure, before it is decoded. The decoders here are lenient on purpose
//! (a JPEG cut off half way still decodes, its missing rows filled in), which is right for a person's own file and
//! wrong for one that came over the network: there a short body is a failed transfer, not a picture. So:
//!
//! - PNG: every chunk lies inside the file with a correct CRC-32, and the file ends with `IEND`, nothing after it.
//! - JPEG: the segments from `SOI` follow one another with their lengths inside the file, every scan's entropy data
//!   is followed by a marker, and the file ends with `EOI`, nothing after it.
//! - WebP: the RIFF length is the file's length less eight, and the chunks inside it fill it exactly.
//!
//! and then the whole file decodes.

use crate::decode::sniff;
use crate::{Error, Format};

/// `Ok` when `bytes` is a whole PNG, JPEG or WebP by the rules above and decodes; the reason otherwise.
pub fn check_complete(bytes: &[u8]) -> Result<(), Error> {
    match sniff(bytes).ok_or(Error::Unrecognised)? {
        Format::Png => png(bytes),
        Format::Jpeg => jpeg(bytes),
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

fn jpeg(bytes: &[u8]) -> Result<(), &'static str> {
    const CUT: &str = "JPEG cut off";
    let n = bytes.len();
    let mut at = 2;
    loop {
        if *bytes.get(at).ok_or(CUT)? != 0xFF {
            return Err("JPEG segment does not start with a marker");
        }
        // Fill bytes before a marker are allowed.
        while bytes.get(at + 1) == Some(&0xFF) {
            at += 1;
        }
        let marker = *bytes.get(at + 1).ok_or(CUT)?;
        at += 2;
        match marker {
            0xD9 => return if at == n { Ok(()) } else { Err("bytes after EOI") },
            0xD8 => return Err("a second SOI"),
            0x01 | 0xD0..=0xD7 => continue,
            _ => {}
        }
        let len = usize::from(u16::from_be_bytes([*bytes.get(at).ok_or(CUT)?, *bytes.get(at + 1).ok_or(CUT)?]));
        if len < 2 {
            return Err("JPEG segment length under 2");
        }
        at = at.checked_add(len).filter(|&e| e <= n).ok_or(CUT)?;
        if marker == 0xDA {
            // Entropy-coded data runs to the next marker that is not a stuffed zero or a restart.
            loop {
                match (bytes.get(at), bytes.get(at + 1)) {
                    (Some(0xFF), Some(0x00 | 0xD0..=0xD7)) => at += 2,
                    (Some(0xFF), Some(0xFF)) => at += 1,
                    (Some(0xFF), Some(_)) => break,
                    (Some(_), _) => at += 1,
                    (None, _) => return Err(CUT),
                }
            }
        }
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

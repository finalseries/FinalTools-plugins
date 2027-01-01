//! What a file is, by its first bytes and its extension.

use serde::{Deserialize, Serialize};

/// How much of a file is read to tell what it is.
pub const HEAD: usize = 4_096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Format {
    Png,
    Jpeg,
    Gif,
    WebP,
    Pdf,
    Bmp,
    Tiff,
    Zip,
    Heic,
    Avif,
    /// By its extension alone: its beginning is too short to tell it by.
    Ico,
    /// So are these. Of the one what tells it is not at the beginning, and of the other it is too short.
    Tar,
    Gzip,
    SevenZ,
}

impl Format {
    pub const ALL: [Format; 14] = [
        Format::Png,
        Format::Jpeg,
        Format::Gif,
        Format::WebP,
        Format::Pdf,
        Format::Bmp,
        Format::Tiff,
        Format::Zip,
        Format::Heic,
        Format::Avif,
        Format::Ico,
        Format::Tar,
        Format::Gzip,
        Format::SevenZ,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Format::Png => "PNG",
            Format::Jpeg => "JPEG",
            Format::Gif => "GIF",
            Format::WebP => "WebP",
            Format::Pdf => "PDF",
            Format::Bmp => "BMP",
            Format::Tiff => "TIFF",
            Format::Zip => "ZIP",
            Format::Heic => "HEIC",
            Format::Avif => "AVIF",
            Format::Ico => "ICO",
            Format::Tar => "TAR",
            Format::Gzip => "GZIP",
            Format::SevenZ => "7Z",
        }
    }

    /// The extensions its files have.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Format::Png => &["png", "apng"],
            Format::Jpeg => &["jpg", "jpeg", "jpe", "jfif"],
            Format::Gif => &["gif"],
            Format::WebP => &["webp"],
            Format::Pdf => &["pdf"],
            Format::Bmp => &["bmp", "dib"],
            Format::Tiff => &["tif", "tiff"],
            Format::Zip => &["zip"],
            Format::Heic => &["heic", "heif", "hif"],
            Format::Avif => &["avif"],
            Format::Ico => &["ico"],
            Format::Tar => &["tar"],
            Format::Gzip => &["gz", "tgz"],
            Format::SevenZ => &["7z"],
        }
    }

    pub fn of_extension(extension: &str) -> Option<Format> {
        let has = |f: &Format| f.extensions().contains(&extension);
        Format::ALL.into_iter().find(has)
    }
}

/// Whether it is what a part of an archive that was cut in several is called: `001` and on, or `z01`, `r00`.
pub fn is_part(extension: &str) -> bool {
    let digits = extension.strip_prefix(['z', 'r']);
    let long = if digits.is_some() { 2 } else { 3 };
    let digits = digits.unwrap_or(extension);
    digits.len() == long && digits.bytes().all(|b| b.is_ascii_digit())
}

/// The format a file's first bytes say it has. `head` is the first [`HEAD`] of them, or all there are; more is not looked
/// at. The beginnings of BMP, TIFF and ZIP are short, or other formats' too, so those also take the right extension or none.
pub fn by_head(head: &[u8], extension: Option<&str>) -> Option<Format> {
    let head = &head[..head.len().min(HEAD)];
    let named = |f: Format| extension.is_none_or(|e| f.extensions().contains(&e));
    let format = match head {
        [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, ..] => Format::Png,
        [0xFF, 0xD8, 0xFF, ..] => Format::Jpeg,
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Format::Gif,
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Format::WebP,
        [b'%', b'P', b'D', b'F', b'-', ..] => Format::Pdf,
        [b'B', b'M', ..] if named(Format::Bmp) => Format::Bmp,
        [0x49, 0x49, 0x2A, 0, ..] | [0x4D, 0x4D, 0, 0x2A, ..] if named(Format::Tiff) => {
            Format::Tiff
        }
        [b'P', b'K', 3, 4, ..] | [b'P', b'K', 5, 6, ..] if named(Format::Zip) => Format::Zip,
        // The first part of one that was cut in several begins so as well, and has no index.
        [b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C, ..] if !extension.is_some_and(is_part) => {
            Format::SevenZ
        }
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => return by_brand(head),
        _ => return None,
    };
    Some(format)
}

/// By the four letters a file of the `ftyp` family names itself with: the main ones, or else the first of the others that
/// says which. A film has none of them.
fn by_brand(head: &[u8]) -> Option<Format> {
    let of = |brand: &[u8]| match brand {
        b"heic" | b"heix" | b"heim" | b"heis" => Some(Format::Heic),
        b"avif" | b"avis" => Some(Format::Avif),
        _ => None,
    };
    // A length of 1 says that the length is the eight bytes after the letters.
    let (length, at) = match u32::from_be_bytes(*head.first_chunk()?) {
        1 => (u64::from_be_bytes(*head.get(8..)?.first_chunk()?), 16),
        length => (length.into(), 8),
    };
    let end = head.len().min(usize::try_from(length).unwrap_or(HEAD));
    let main = head.get(at..at + 4).filter(|_| end >= at + 4);
    let others = head.get(at + 8..end).unwrap_or_default().as_chunks::<4>().0;
    main.and_then(of)
        .or_else(|| others.iter().find_map(|brand| of(brand)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ftyp(length: u32, main: &[u8; 4], others: &[&[u8; 4]]) -> Vec<u8> {
        let mut head = length.to_be_bytes().to_vec();
        head.extend(b"ftyp");
        head.extend(main);
        head.extend([0; 4]);
        others.iter().for_each(|b| head.extend(*b));
        head
    }

    #[test]
    fn a_long_length_moves_the_brands() {
        let of = |length: u64, main: &[u8; 4], other: &[u8; 4]| {
            let mut head = b"\0\0\0\x01ftyp".to_vec();
            head.extend(length.to_be_bytes());
            head.extend(main);
            head.extend([0; 4]);
            head.extend(other);
            head
        };
        assert_eq!(by_head(&of(28, b"heic", b"mif1"), None), Some(Format::Heic));
        assert_eq!(by_head(&of(28, b"mif1", b"avif"), None), Some(Format::Avif));
        // It ends before the brand.
        assert_eq!(by_head(&of(24, b"mif1", b"avif"), None), None);
        assert_eq!(by_head(&of(16, b"heic", b"mif1"), None), None);
        let whole = of(u64::MAX, b"mif1", b"avif");
        assert_eq!(by_head(&whole, None), Some(Format::Avif));
        for n in 0..whole.len() {
            assert_eq!(by_head(&whole[..n], None), None, "{n}");
        }
    }

    #[test]
    fn a_beginning_that_is_long_enough_tells_whatever_the_extension() {
        for (head, format) in [
            (&b"\x89PNG\r\n\x1a\n...."[..], Format::Png),
            (b"\xFF\xD8\xFF\xE0", Format::Jpeg),
            (b"GIF87a", Format::Gif),
            (b"GIF89a....", Format::Gif),
            (b"RIFF\x01\x02\x03\x04WEBPVP8 ", Format::WebP),
            (b"%PDF-1.7", Format::Pdf),
            (b"7z\xBC\xAF\x27\x1C", Format::SevenZ),
        ] {
            for extension in [None, Some("txt"), Some("png"), Some("bin")] {
                assert_eq!(by_head(head, extension), Some(format), "{head:?}");
            }
            // Shorter than it takes: not that format, and nothing out of bounds.
            for n in 0..3 {
                assert_eq!(by_head(&head[..n], None), None);
            }
        }
        for other in [
            &b"\x89PNG\r\n\x1a\r"[..],
            b"\xFF\xD8",
            b"\xFF\xD8\x00",
            b"GIF88a",
            b"RIFF\x01\x02\x03\x04WAVE",
            b"%PDF1",
            b"",
        ] {
            assert_eq!(by_head(other, Some("png")), None, "{other:?}");
        }
    }

    #[test]
    fn a_short_beginning_needs_the_extension_or_none() {
        for (head, format, wrong) in [
            (&b"BM..."[..], Format::Bmp, "txt"),
            (b"\x49\x49\x2A\0", Format::Tiff, "cr2"),
            (b"\x4D\x4D\0\x2A", Format::Tiff, "nef"),
            (b"PK\x03\x04", Format::Zip, "docx"),
            (b"PK\x05\x06", Format::Zip, "xlsx"),
        ] {
            assert_eq!(by_head(head, None), Some(format));
            for right in format.extensions() {
                assert_eq!(by_head(head, Some(right)), Some(format));
            }
            assert_eq!(by_head(head, Some(wrong)), None);
        }
    }

    #[test]
    fn brands_tell_heic_from_avif_and_both_from_a_film() {
        let of = |head: &[u8]| by_head(head, Some("jpg"));
        assert_eq!(of(&ftyp(16, b"heic", &[])), Some(Format::Heic));
        assert_eq!(of(&ftyp(16, b"avis", &[])), Some(Format::Avif));
        assert_eq!(
            of(&ftyp(24, b"mif1", &[b"miaf", b"heix"])),
            Some(Format::Heic)
        );
        assert_eq!(
            of(&ftyp(24, b"mif1", &[b"avif", b"heic"])),
            Some(Format::Avif)
        );
        // Both: the main one counts.
        assert_eq!(of(&ftyp(20, b"heic", &[b"avif"])), Some(Format::Heic));
        assert_eq!(of(&ftyp(24, b"isom", &[b"iso2", b"mp41"])), None);
        // What is behind the length it gives is not its own, and neither is what is behind the 4,096 bytes.
        assert_eq!(of(&ftyp(20, b"mif1", &[b"miaf", b"heic"])), None);
        let far = vec![b"miaf"; 1_020];
        let mut far = ftyp(u32::MAX, b"mif1", &far);
        assert_eq!(far.len(), HEAD);
        far.extend(b"heic");
        assert_eq!(of(&far), None);
        far[HEAD - 4..HEAD].copy_from_slice(b"heic");
        assert_eq!(of(&far), Some(Format::Heic));
        // A length that is too small, a brand that is cut off.
        assert_eq!(of(&ftyp(0, b"heic", &[])), None);
        assert_eq!(of(&ftyp(20, b"mif1", &[b"heic"])[..18]), None);
        assert_eq!(of(b"\0\0\0\x18ftyphe"), None);
    }

    #[test]
    fn a_part_of_a_7z_is_none() {
        let head = b"7z\xBC\xAF\x27\x1C\0\x04";
        assert_eq!(by_head(head, Some("001")), None);
        assert_eq!(by_head(head, Some("7z")), Some(Format::SevenZ));
    }

    #[test]
    fn parts_have_a_number() {
        for part in ["001", "002", "999", "z01", "z10", "r00"] {
            assert!(is_part(part), "{part}");
        }
        for other in [
            "", "1", "01", "0001", "z1", "z001", "7z", "zip", "zz1", "00a", "a01", "rar",
        ] {
            assert!(!is_part(other), "{other}");
        }
    }

    #[test]
    fn no_extension_is_two_formats() {
        for format in Format::ALL {
            for extension in format.extensions() {
                assert_eq!(Format::of_extension(extension), Some(format));
            }
        }
        assert_eq!(Format::of_extension("txt"), None);
    }
}

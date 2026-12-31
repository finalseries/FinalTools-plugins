//! A picture without what is noted about it: when, where and with what it was taken, by whom, what was done to it, a smaller
//! one of it. Its dots are not touched, so nothing is lost of how it looks. Which way is up and how its colours are meant is
//! part of that, and stays.

use crate::picture::{jpeg_parts, noted, png_part};
use crate::{Failed, Result};

pub fn bare(bytes: &[u8]) -> Result<Vec<u8>> {
    // One that moves has its days in more places than are looked at here.
    let moves = |b: &[u8]| {
        let all = parts(b, 0..b.len()).unwrap_or_default();
        all.iter().any(|p| p.0 == *b"moov")
    };
    let made = match bytes {
        [0xFF, 0xD8, 0xFF, ..] => jpeg(bytes),
        [0x89, b'P', b'N', b'G', ..] => png(bytes),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => webp(bytes),
        [_, _, _, _, b'f', b't', b'y', b'p', ..] if moves(bytes) => return Err(Failed::Unfit),
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => heif(bytes),
        _ => return Err(Failed::Unknown),
    };
    made.ok_or(Failed::Damaged)
}

/// EXIF that only says which way is up. None when it is as it is stored.
fn only_turn(turn: u16) -> Option<Vec<u8>> {
    let turned = (2..=8).contains(&turn);
    turned.then(|| {
        let mut notes = b"MM\0\x2A\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01".to_vec();
        notes.extend(turn.to_be_bytes());
        // The rest of the four bytes of the number, and where the next list is: nowhere.
        notes.extend([0; 6]);
        notes
    })
}

fn jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
    const NOTES: &[u8] = b"Exif\0\0";
    let (mut turn, mut rest) = (1, Vec::with_capacity(bytes.len()));
    let ends = jpeg_parts(bytes, |marker, part| {
        let inside = part.get(4..).unwrap_or_default();
        let stays = match marker {
            0xE1 if inside.starts_with(NOTES) => {
                turn = noted(inside);
                false
            }
            // Of these two only how its colours are meant. Another picture may be told of in the first.
            0xE2 => inside.starts_with(b"ICC_PROFILE\0"),
            0xEE => inside.starts_with(b"Adobe"),
            0xE1 | 0xE3..=0xEF | 0xFE => false,
            _ => true,
        };
        if stays {
            rest.extend(part);
        }
    });
    if !ends {
        return None;
    }
    let mut all = vec![0xFF, 0xD8];
    // It is first, or after what says that it is a JPEG file.
    if let Some(notes) = only_turn(turn) {
        if let [0xFF, 0xE0, high, low, ..] = *rest {
            let head = 2 + usize::from(u16::from_be_bytes([high, low]));
            all.extend(rest.drain(..head.min(rest.len())));
        }
        all.extend([0xFF, 0xE1]);
        all.extend(((2 + NOTES.len() + notes.len()) as u16).to_be_bytes());
        all.extend(NOTES);
        all.extend(notes);
    }
    all.extend(rest);
    Some(all)
}

fn png(bytes: &[u8]) -> Option<Vec<u8>> {
    // Of what need not be there only what is needed to show it, or to have it move.
    const STAY: [&[u8; 4]; 17] = [
        b"tRNS", b"gAMA", b"cHRM", b"sRGB", b"iCCP", b"cICP", b"mDCV", b"cLLI", b"sBIT", b"bKGD",
        b"pHYs", b"hIST", b"sPLT", b"acTL", b"fcTL", b"fdAT", b"sTER",
    ];
    let turn = png_part(bytes, b"eXIf").map_or(1, noted);
    let mut all = bytes.get(..8)?.to_vec();
    let mut at = 8;
    loop {
        let head = bytes.get(at..at + 8)?;
        let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let name: &[u8; 4] = head[4..].try_into().ok()?;
        let end = at.checked_add(length)?.checked_add(12)?;
        let part = bytes.get(at..end)?;
        // A small first letter is of what need not be there.
        if name[0].is_ascii_uppercase() || STAY.contains(&name) {
            all.extend(part);
        }
        if name == b"IHDR" {
            if let Some(notes) = only_turn(turn) {
                all.extend((notes.len() as u32).to_be_bytes());
                let said = [b"eXIf", &notes[..]].concat();
                all.extend(&said);
                let mut sum = flate2::Crc::new();
                sum.update(&said);
                all.extend(sum.sum().to_be_bytes());
            }
        }
        if name == b"IEND" {
            return Some(all);
        }
        at = end;
    }
}

fn webp(bytes: &[u8]) -> Option<Vec<u8>> {
    /// That there are such notes, in the first part.
    const EXIF: u8 = 0x08;
    const XMP: u8 = 0x04;
    let number = |at: usize| Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?) as usize);
    let end = number(4)?.checked_add(8)?;
    let (mut turn, mut all) = (1, bytes.get(..12)?.to_vec());
    let mut at = 12;
    while at + 8 <= end {
        let length = number(at + 4)?;
        let next = at.checked_add(8 + length + length % 2)?;
        // The last one may be without the byte that makes it even.
        let part = bytes.get(at..next.min(bytes.len()))?;
        let inside = part.get(8..8 + length)?;
        match &part[..4] {
            b"EXIF" => turn = noted(inside),
            b"XMP " => {}
            b"VP8 " | b"VP8L" | b"VP8X" | b"ALPH" | b"ANIM" | b"ANMF" | b"ICCP" => {
                let from = all.len();
                all.extend(part);
                all.resize(from + next - at, 0);
            }
            _ => {}
        }
        at = next;
    }
    let is_long = all.get(12..16) == Some(b"VP8X");
    if is_long {
        *all.get_mut(20)? &= !(EXIF | XMP);
    }
    if let (Some(notes), true) = (only_turn(turn), is_long) {
        all[20] |= EXIF;
        all.extend(b"EXIF");
        all.extend((notes.len() as u32).to_le_bytes());
        all.extend(notes);
    }
    let length = (all.len() - 8) as u32;
    all[4..8].copy_from_slice(&length.to_le_bytes());
    // There has to be a picture.
    (all.len() > 20).then_some(all)
}

/// A part of a file of boxes: its name, and what is in it, by place.
type Part = ([u8; 4], std::ops::Range<usize>);

fn parts(bytes: &[u8], within: std::ops::Range<usize>) -> Option<Vec<Part>> {
    let (mut all, mut at) = (Vec::new(), within.start);
    while at < within.end {
        let head: [u8; 8] = *bytes.get(at..within.end)?.first_chunk()?;
        let name = [head[4], head[5], head[6], head[7]];
        let (from, length) = match u32::from_be_bytes([head[0], head[1], head[2], head[3]]) {
            0 => (8, within.end - at),
            1 => {
                let long = u64::from_be_bytes(*bytes.get(at + 8..)?.first_chunk()?);
                (16, usize::try_from(long).ok()?)
            }
            n => (8, n as usize),
        };
        let end = at.checked_add(length).filter(|end| *end <= within.end)?;
        if length < from {
            return None;
        }
        all.push((name, at + from..end));
        at = end;
    }
    Some(all)
}

/// Numbers of any width, one after another.
struct Reads<'a>(&'a [u8]);

impl Reads<'_> {
    fn next(&mut self, width: usize) -> Option<usize> {
        let (number, rest) = self.0.split_at_checked(width)?;
        self.0 = rest;
        let all = number
            .iter()
            .try_fold(0_usize, |n, b| n.checked_mul(256)?.checked_add((*b).into()));
        all
    }
}

/// The notes are at places that a list tells of. What is there is written over, so that no other place changes. Which way is up
/// is noted elsewhere in these.
fn heif(bytes: &[u8]) -> Option<Vec<u8>> {
    /// What there is to say, with nothing said: where it begins, and a list of none.
    const NOTHING: &[u8] = b"\0\0\0\0MM\0\x2A\0\0\0\x08\0\0\0\0\0\0";
    let find =
        |all: &[Part], name: &[u8; 4]| all.iter().find(|p| p.0 == *name).map(|p| p.1.clone());
    let top = parts(bytes, 0..bytes.len())?;
    let meta = find(&top, b"meta")?;
    let meta = parts(bytes, meta.start + 4..meta.end)?;
    let data = find(&meta, b"idat").map_or(0, |d| d.start);

    // What each is.
    let list = find(&meta, b"iinf")?;
    let version = *bytes.get(list.start)?;
    let from = list.start + if version == 0 { 6 } else { 8 };
    let mut notes = Vec::new();
    for (name, at) in parts(bytes, from..list.end)? {
        let version = *bytes.get(at.start)?;
        // Those before say nothing of a kind, and are not in use.
        if &name != b"infe" || version < 2 {
            continue;
        }
        let mut reads = Reads(bytes.get(at.start + 4..at.end)?);
        let number = reads.next(if version == 2 { 2 } else { 4 })?;
        reads.next(2)?;
        match reads.0.get(..4)? {
            b"Exif" => notes.push((number, true)),
            // XMP.
            b"mime" => notes.push((number, false)),
            _ => {}
        }
    }

    // Where they are.
    let mut all = bytes.to_vec();
    for (name, at) in &top {
        // A phone adds a film, or what it alone knows of. Only these are of the picture.
        if [b"ftyp", b"meta", b"mdat"].contains(&name) {
            continue;
        }
        // The name is right before what is in it, or before a long length.
        let is_long = bytes.get(at.start - 4..at.start) != Some(name);
        let named = at.start - if is_long { 12 } else { 4 };
        all.get_mut(named..named + 4)?.copy_from_slice(b"free");
        all.get_mut(at.clone())?.fill(0);
    }
    let list = find(&meta, b"iloc")?;
    let version = *bytes.get(list.start)?;
    let mut reads = Reads(bytes.get(list.start + 4..list.end)?);
    let widths = reads.next(2)?;
    let width = |n: usize| widths >> (12 - 4 * n) & 15;
    let (offset, length, base) = (width(0), width(1), width(2));
    let index = if version > 0 { width(3) } else { 0 };
    let wide = if version < 2 { 2 } else { 4 };
    for _ in 0..reads.next(wide)? {
        let number = reads.next(wide)?;
        let how = if version > 0 { reads.next(2)? & 15 } else { 0 };
        reads.next(2)?;
        let start = reads.next(base)?;
        let note = notes.iter().find(|n| n.0 == number);
        for part in 0..reads.next(2)? {
            reads.next(index)?;
            let from = start.checked_add(reads.next(offset)?)?;
            let length = reads.next(length)?;
            let Some((_, is_exif)) = note else {
                continue;
            };
            let from = match how {
                0 => from,
                1 => data.checked_add(from)?,
                // It is made of others, which no program does with notes.
                _ => return None,
            };
            let place = all.get_mut(from..from.checked_add(length)?)?;
            place.fill(if *is_exif { 0 } else { b' ' });
            if *is_exif && part == 0 && length >= NOTHING.len() {
                place[..NOTHING.len()].copy_from_slice(NOTHING);
            }
        }
    }
    Some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// EXIF with a place in it, and turned.
    fn notes() -> Vec<u8> {
        let mut notes = only_turn(6).unwrap();
        notes.extend(b"SECRET");
        notes
    }

    fn has(bytes: &[u8], what: &[u8]) -> bool {
        bytes.windows(what.len()).any(|w| w == what)
    }

    #[test]
    fn a_jpeg_keeps_its_dots_its_colours_and_which_way_is_up() {
        let photo = std::fs::read("../../testdata/photo.jpg").unwrap();
        let part = |marker: u8, inside: &[u8]| {
            let mut part = vec![0xFF, marker];
            part.extend((inside.len() as u16 + 2).to_be_bytes());
            part.extend(inside);
            part
        };
        let exif = [b"Exif\0\0", &notes()[..]].concat();
        let mut noted_one = vec![0xFF, 0xD8];
        noted_one.extend(part(0xE1, &exif));
        noted_one.extend(part(0xE1, b"http://ns.adobe.com/xap/1.0/\0SECRET"));
        noted_one.extend(part(0xE2, b"ICC_PROFILE\0\x01\x01colours"));
        noted_one.extend(part(0xE2, b"MPF\0SECRET"));
        noted_one.extend(part(0xFE, b"SECRET"));
        noted_one.extend(&photo[2..]);
        // A phone adds a film.
        noted_one.extend(b"SECRET");
        let made = bare(&noted_one).unwrap();
        assert!(!has(&made, b"SECRET") && has(&made, b"colours"));
        assert_eq!(crate::picture::of_bytes(made.clone()).unwrap().count(), 1);
        let dots = |b: &[u8]| image::load_from_memory(b).unwrap().to_rgb8();
        assert_eq!(dots(&made), dots(&photo));
        let mut turn = 0;
        jpeg_parts(&made, |marker, part| {
            if marker == 0xE1 {
                turn = noted(&part[4..]);
            }
        });
        assert_eq!(turn, 6);
        // Once more changes nothing.
        assert_eq!(bare(&made).unwrap(), made);
        assert!(matches!(bare(&photo[..500]), Err(Failed::Damaged)));
    }

    #[test]
    fn a_png_keeps_its_dots_and_which_way_is_up() {
        let icon = std::fs::read("../../testdata/icon.png").unwrap();
        let part = |name: &[u8; 4], inside: &[u8]| {
            let said = [name, inside].concat();
            let mut sum = flate2::Crc::new();
            sum.update(&said);
            let length = (inside.len() as u32).to_be_bytes();
            [&length[..], &said, &sum.sum().to_be_bytes()].concat()
        };
        let mut noted_one = icon[..33].to_vec();
        noted_one.extend(part(b"eXIf", &notes()));
        noted_one.extend(part(b"tEXt", b"Comment\0SECRET"));
        noted_one.extend(part(b"gAMA", &45455_u32.to_be_bytes()));
        noted_one.extend(&icon[33..]);
        let made = bare(&noted_one).unwrap();
        assert!(!has(&made, b"SECRET") && has(&made, b"gAMA"));
        assert_eq!(png_part(&made, b"eXIf").map(noted), Some(6));
        let dots = |b: &[u8]| image::load_from_memory(b).unwrap().to_rgba8();
        assert_eq!(dots(&made), dots(&icon));
        assert!(matches!(
            bare(&icon[..icon.len() - 20]),
            Err(Failed::Damaged)
        ));
    }

    #[test]
    fn a_webp_says_no_more_that_there_is_something() {
        let part = |name: &[u8; 4], inside: &[u8]| {
            let mut part = name.to_vec();
            part.extend((inside.len() as u32).to_le_bytes());
            part.extend(inside);
            part.resize(part.len().next_multiple_of(2), 0);
            part
        };
        let mut plain = Vec::new();
        image_webp::WebPEncoder::new(&mut plain)
            .encode(&[9; 12], 2, 2, image_webp::ColorType::Rgb8)
            .unwrap();
        let mut noted_one = b"RIFF\0\0\0\0WEBP".to_vec();
        noted_one.extend(part(b"VP8X", &[0x0C, 0, 0, 0, 1, 0, 0, 1, 0, 0]));
        noted_one.extend(&plain[12..]);
        noted_one.extend(part(b"EXIF", &notes()));
        noted_one.extend(part(b"XMP ", b"SECRET!"));
        let length = noted_one.len() as u32 - 8;
        noted_one[4..8].copy_from_slice(&length.to_le_bytes());
        let made = bare(&noted_one).unwrap();
        assert!(!has(&made, b"SECRET"));
        let mut read = image_webp::WebPDecoder::new(std::io::Cursor::new(&made)).unwrap();
        assert_eq!(read.exif_metadata().unwrap().map(|n| noted(&n)), Some(6));
        assert_eq!(read.xmp_metadata().unwrap(), None);
        let mut dots = [0; 12];
        read.read_image(&mut dots).unwrap();
        assert_eq!(dots, [9; 12]);
        // One without any stays as it is.
        assert_eq!(bare(&plain).unwrap(), plain);
    }

    /// Written by hand: a list of three, one with the notes in the file, one in the list's own data.
    #[test]
    fn a_heic_has_its_notes_written_over() {
        let part = |name: &[u8; 4], inside: &[u8]| {
            let length = (inside.len() as u32 + 8).to_be_bytes();
            [&length[..], name, inside].concat()
        };
        let one = |n: u8, kind: &[u8; 4]| {
            part(
                b"infe",
                &[&[2, 0, 0, 0, 0, n, 0, 0], &kind[..], b"\0"].concat(),
            )
        };
        let kinds = [one(1, b"hvc1"), one(2, b"Exif"), one(3, b"mime")].concat();
        let kinds = part(b"iinf", &[&[0, 0, 0, 0, 0, 3], &kinds[..]].concat());
        let exif = [b"\0\0\0\0", &notes()[..]].concat();
        let make = |at: u32| {
            let place = |n: u8, how: u8, from: u32, length: usize| {
                let mut one = vec![0, n, 0, how, 0, 0, 0, 1];
                one.extend(from.to_be_bytes());
                one.extend((length as u32).to_be_bytes());
                one
            };
            let places = [
                &[1, 0, 0, 0, 0x44, 0, 0, 3][..],
                &place(1, 0, at, 4),
                &place(2, 0, at + 4, exif.len()),
                &place(3, 1, 2, 6),
            ]
            .concat();
            let inside = [
                &[0; 4][..],
                &kinds,
                &part(b"iloc", &places),
                &part(b"idat", b"..SECRET"),
            ]
            .concat();
            let head = [part(b"ftyp", b"heic\0\0\0\0"), part(b"meta", &inside)].concat();
            let at = head.len() as u32 + 8;
            (
                at,
                [head, part(b"mdat", &[b"DOTS", &exif[..]].concat())].concat(),
            )
        };
        let (at, _) = make(0);
        let (_, whole) = make(at);
        assert!(has(&whole, b"SECRET"));
        let made = bare(&whole).unwrap();
        assert_eq!(made.len(), whole.len());
        assert!(!has(&made, b"SECRET") && has(&made, b"DOTS") && has(&made, b".."));
        // A phone adds a film, in a box with a short or a long length.
        let film = part(b"mpvd", b"SECRET");
        let long = [&[0, 0, 0, 1][..], b"sefd", &22_u64.to_be_bytes(), b"SECRET"].concat();
        let with_film = [&whole[..], &film, &long].concat();
        let without = bare(&with_film).unwrap();
        assert_eq!(without.len(), with_film.len());
        assert!(without.starts_with(&made));
        assert!(!has(&without, b"SECRET") && !has(&without, b"mpvd") && !has(&without, b"sefd"));
        let moving = [&whole[..], &part(b"moov", b"SECRET")].concat();
        assert!(matches!(bare(&moving), Err(Failed::Unfit)));
        for end in 0..whole.len() - exif.len() {
            assert!(!matches!(bare(&whole[..end]), Ok(made) if has(&made, b"SECRET")));
        }
    }
}

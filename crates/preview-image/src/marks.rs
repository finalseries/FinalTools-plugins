//! What a file says of its picture beside the dots: which way up it is, what its colours are, and how it is stored, by which
//! the memory that decoding takes can be told beforehand. Read here, and not by Windows, where that knows only some of it.

use std::io::{Read, Seek, SeekFrom};

use safe_read::kind::Format;
use safe_read::source::Fault;
use safe_read::worker::Input;

use crate::color::Described;
use crate::file::File;
use crate::plan::{Costs, BYTES};
use crate::turn::{noted, Order, Turn};

#[derive(Debug)]
pub struct Marks {
    pub turn: Turn,
    pub described: Described,
    pub costs: Costs,
    pub moves: bool,
    /// Of a PNG or JPEG.
    pub size: (u32, u32),
    /// How many bytes come of one of a PNG's dots.
    pub dot: usize,
    /// All of it is there before the first row is.
    pub waits: bool,
    /// The end of the file is missing, which Windows may not notice.
    pub is_cut: bool,
}

impl Marks {
    pub fn none() -> Marks {
        Marks {
            turn: Turn::NONE,
            described: Described::Nothing,
            costs: Costs {
                base: 14 << 20,
                each: 0.0,
            },
            moves: false,
            size: (0, 0),
            dot: 0,
            waits: false,
            is_cut: false,
        }
    }
}

/// Without the end of it nothing more is known: what is wrong with the file its decoder will say.
fn at(input: &mut Input, at: u64, length: usize) -> Result<Vec<u8>, Fault> {
    let mut bytes = vec![0; length];
    let read = input.read_at(at, &mut bytes)?;
    bytes.truncate(read);
    Ok(bytes)
}

/// <https://www.w3.org/Graphics/JPEG/itu-t81.pdf>, and <https://www.color.org/ICC1v42_2006-05.pdf> for where a profile is.
pub fn jpeg(input: &mut Input) -> Result<Marks, Fault> {
    let mut marks = Marks::none();
    let (mut file, failed) = File::new(input);
    // Of each dot, what is kept of it until all rows came; and how many colours there are.
    let mut kept = 0.0;
    let mut colours = 0;
    let mut waits = false;
    let mut size = (0, 0);
    // A profile may be in several pieces, each with its number.
    let mut profile = std::collections::BTreeMap::new();
    let mut look = || -> std::io::Result<()> {
        file.seek(SeekFrom::Start(2))?;
        let mut byte = [0];
        for _ in 0..4_096 {
            // Any number of 0xFF may be before the number.
            file.read_exact(&mut byte)?;
            if byte[0] != 0xFF {
                break;
            }
            while byte[0] == 0xFF {
                file.read_exact(&mut byte)?;
            }
            let mark = byte[0];
            if mark == 1 || (0xD0..=0xD8).contains(&mark) {
                continue;
            }
            let mut length = [0; 2];
            file.read_exact(&mut length)?;
            let length = usize::from(u16::from_be_bytes(length)).saturating_sub(2);
            let is_size = (0xC0..=0xCF).contains(&mark) && ![0xC4, 0xC8, 0xCC].contains(&mark);
            if !is_size && ![0xE1, 0xE2, 0xDA].contains(&mark) {
                file.seek_relative(length as i64)?;
                continue;
            }
            let mut bytes = vec![0; length];
            file.read_exact(&mut bytes)?;
            if mark == 0xE1 {
                if bytes.starts_with(b"Exif\0\0") && marks.turn == Turn::NONE {
                    marks.turn = noted(&bytes);
                }
            } else if mark == 0xE2 {
                if let Some([number, _, piece @ ..]) = bytes.strip_prefix(b"ICC_PROFILE\0") {
                    profile.insert(*number, piece.to_vec());
                }
            } else if mark == 0xDA {
                // Not all colours in one go.
                waits |= bytes.first().is_some_and(|n| *n < colours);
                break;
            } else {
                waits = [0xC2, 0xC6, 0xCA, 0xCE].contains(&mark);
                colours = bytes.get(5).copied().unwrap_or(0);
                if let Some([_, h1, h2, w1, w2]) = bytes.first_chunk() {
                    let side = |a: &u8, b: &u8| u16::from_be_bytes([*a, *b]).into();
                    size = (side(w1, w2), side(h1, h2));
                }
                let parts = bytes.get(6..).unwrap_or_default().as_chunks::<3>().0;
                let of = |p: &[u8; 3]| (f64::from(p[1] >> 4), f64::from(p[1] & 15));
                let most = parts
                    .iter()
                    .map(of)
                    .fold((1.0_f64, 1.0_f64), |a, b| (a.0.max(b.0), a.1.max(b.1)));
                let all = parts.iter().map(of);
                let all: f64 = all.map(|(x, y)| x * y / (most.0 * most.1)).sum();
                // Two bytes for each number of a block.
                kept = all * 2.0;
            }
        }
        Ok(())
    };
    let _ = look();
    if let safe_read::worker::Problem::Reading(fault) = failed.why() {
        return Err(fault);
    }
    marks.size = size;
    if waits {
        marks.costs.each = kept;
    }
    if !profile.is_empty() {
        let pieces: Vec<_> = profile.into_values().collect();
        marks.described = Described::Icc(pieces.concat());
    }
    Ok(marks)
}

/// <https://www.w3.org/TR/png-3/>
pub fn png(input: &mut Input) -> Result<Marks, Fault> {
    let mut marks = Marks::none();
    let scan_rest = input.size() <= BYTES;
    {
        // The chunk scan will read the first piece again before any rows are sent.
        let (file, failed) = if scan_rest {
            File::for_header(input)
        } else {
            File::new(input)
        };
        let limits = png::Limits { bytes: 32 << 20 };
        let mut decoder = png::Decoder::new_with_limits(file, limits);
        decoder.set_ignore_text_chunk(true);
        if let Ok(reader) = decoder.read_info() {
            let info = reader.info();
            marks.described = described(info);
            marks.waits = info.interlaced;
            marks.size = info.size();
            let numbers = match info.color_type {
                png::ColorType::Indexed => 4,
                // What is not to be seen may be told by its colour.
                kind => kind.samples() + usize::from(info.trns.is_some()),
            };
            let deep = info.bit_depth == png::BitDepth::Sixteen;
            marks.dot = numbers * if deep { 2 } else { 1 };
            if let Some(notes) = &info.exif_metadata {
                marks.turn = noted(notes);
            }
            marks.moves = info.animation_control.is_some_and(|a| a.num_frames > 1);
            if info.interlaced {
                marks.costs.each = info.raw_row_length() as f64 / f64::from(info.width);
            }
        }
        if let safe_read::worker::Problem::Reading(fault) = failed.why() {
            return Err(fault);
        }
    }
    // One that is larger is not shown.
    if scan_rest {
        let rest = rest(input)?;
        marks.is_cut = !rest.ends;
        if marks.turn == Turn::NONE {
            marks.turn = rest.notes.as_deref().map_or(Turn::NONE, noted);
        }
    }
    Ok(marks)
}

/// What a PNG has behind its dots.
#[derive(Default)]
struct Rest {
    /// It goes on to the last piece, and that is whole.
    ends: bool,
    notes: Option<Vec<u8>>,
}

/// Goes from piece to piece: only the one before says where the next begins.
fn rest(input: &mut Input) -> Result<Rest, Fault> {
    /// More than notes are.
    const NOTES: u64 = 1 << 20;
    let mut found = Rest::default();
    let (mut file, failed) = File::new(input);
    let mut look = || -> std::io::Result<()> {
        file.seek(SeekFrom::Start(8))?;
        let mut is_behind = false;
        loop {
            let mut head = [0; 8];
            file.read_exact(&mut head)?;
            let [a, b, c, d, kind @ ..] = head;
            let mut left = u64::from(u32::from_be_bytes([a, b, c, d]));
            match &kind {
                b"IEND" => {
                    let mut check = [0; 4];
                    file.read_exact(&mut check)?;
                    found.ends = left == 0 && check == [0xAE, 0x42, 0x60, 0x82];
                    return Ok(());
                }
                b"IDAT" => is_behind = true,
                b"eXIf" if is_behind && found.notes.is_none() => {
                    let mut notes = Vec::new();
                    let read = (&mut file).take(left.min(NOTES)).read_to_end(&mut notes)?;
                    left -= read as u64;
                    found.notes = Some(notes);
                }
                _ => {}
            }
            // And what it is checked with.
            file.seek_relative(left as i64 + 4)?;
        }
    };
    let ended = look();
    match (ended, failed.why()) {
        (Err(_), safe_read::worker::Problem::Reading(fault)) => Err(fault),
        // Where it stops, so does the file.
        _ => Ok(found),
    }
}

fn described(info: &png::Info) -> Described {
    if let Some(coded) = info.coding_independent_code_points {
        return self::coded(coded.color_primaries, coded.transfer_function);
    }
    if let Some(profile) = &info.icc_profile {
        return Described::Icc(profile.to_vec());
    }
    let Some(gamma) = info.gama_chunk.filter(|_| info.srgb.is_none()) else {
        return Described::Nothing;
    };
    let points = info
        .chrm_chunk
        .map(|c| [c.white, c.red, c.green, c.blue].map(|(x, y)| (x.into_value(), y.into_value())));
    const SRGB: [(f32, f32); 4] = [(0.3127, 0.329), (0.64, 0.33), (0.3, 0.6), (0.15, 0.06)];
    let is_srgb = points.is_none_or(|points| {
        let mut both = points.iter().zip(SRGB);
        both.all(|(a, b)| (a.0 - b.0).abs() < 0.002 && (a.1 - b.1).abs() < 0.002)
    });
    // What programs write that mean sRGB.
    if is_srgb && (gamma.into_value() - 0.45455).abs() < 0.001 {
        return Described::Nothing;
    }
    Described::Curve {
        exponent: 1.0 / gamma.into_value(),
        points,
    }
}

fn coded(primaries: u8, transfer: u8) -> Described {
    let coded = Described::Coded {
        // Those of a film that says nothing are the screen's; and so is the light, which films write a little otherwise
        // and nobody means that.
        primaries: if primaries == 2 { 1 } else { primaries },
        transfer: match transfer {
            1 | 2 | 6 | 14 | 15 => 13,
            other => other,
        },
    };
    match coded {
        Described::Coded {
            primaries: 1,
            transfer: 13,
        } => Described::Nothing,
        coded => coded,
    }
}

/// <https://www.itu.int/itudoc/itu-t/com16/tiff-fx/docs/tiff6.pdf>
pub fn tiff(input: &mut Input) -> Result<Marks, Fault> {
    let mut marks = Marks::none();
    let Some(order) = Order::of(input.head()) else {
        return Ok(marks);
    };
    let Some(first) = order.long(input.head(), 4) else {
        return Ok(marks);
    };
    let count = at(input, first.into(), 2)?;
    if let Some(count) = order.short(&count, 0) {
        let entries = at(input, u64::from(first) + 2, usize::from(count) * 12)?;
        marks.turn = order.turn(&entries).unwrap_or(Turn::NONE);
        if let Some((from, length)) = order.profile(&entries) {
            const MOST: u32 = 16 << 20;
            marks.described = Described::Icc(at(input, from.into(), length.min(MOST) as usize)?);
        }
    }
    Ok(marks)
}

/// HEIC and AVIF: <https://standards.iso.org/ittf/PubliclyAvailableStandards/> 14496-12 and 23008-12. Windows turns them
/// itself, so only the colours are looked for.
pub fn heif(input: &mut Input, costs: Costs) -> Result<Marks, Fault> {
    let mut found = Described::Nothing;
    // In `meta`, which is at the beginning, or behind the dots.
    let end = input.size();
    let mut from = 0;
    for _ in 0..64 {
        let head = at(input, from, 16)?;
        let Some((kind, begin, length)) = piece(&head) else {
            break;
        };
        let length = if length == 0 { end - from } else { length };
        if &kind == b"meta" {
            const MOST: u64 = 16 << 20;
            let inside = length.saturating_sub(begin).min(MOST) as usize;
            let inside = at(input, from + begin, inside)?;
            // After its version.
            found = shown_colours(inside.get(4..).unwrap_or_default());
            break;
        }
        match from.checked_add(length) {
            Some(next) if next < end => from = next,
            _ => break,
        }
    }
    Ok(Marks {
        described: found,
        costs,
        ..Marks::none()
    })
}

/// What a piece is, where its inside begins and how long it is with all.
fn piece(bytes: &[u8]) -> Option<([u8; 4], u64, u64)> {
    let length = u32::from_be_bytes(*bytes.first_chunk()?);
    let kind = *bytes.get(4..)?.first_chunk()?;
    let (begin, length) = match length {
        1 => (16, u64::from_be_bytes(*bytes.get(8..)?.first_chunk()?)),
        length => (8, length.into()),
    };
    (length == 0 || length >= begin).then_some((kind, begin, length))
}

fn pieces(mut all: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let (kind, begin, length) = piece(all)?;
        let length = if length == 0 {
            all.len() as u64
        } else {
            length
        };
        let length = usize::try_from(length).unwrap_or(usize::MAX).min(all.len());
        let inside = all.get(begin as usize..length)?;
        all = &all[length..];
        Some((kind, inside))
    })
}

fn within<'a>(all: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    pieces(all)
        .find(|(k, _)| k == kind)
        .map(|(_, inside)| inside)
}

/// Numbers, one after another.
struct Numbers<'a>(&'a [u8]);

impl Numbers<'_> {
    fn next(&mut self, bytes: usize) -> Option<u32> {
        let (number, rest) = self.0.split_at_checked(bytes)?;
        self.0 = rest;
        Some(number.iter().fold(0, |n, b| n << 8 | u32::from(*b)))
    }

    /// Of so many bytes, or of twice as many.
    fn either(&mut self, wide: bool, bytes: usize) -> Option<u32> {
        self.next(if wide { bytes * 2 } else { bytes })
    }
}

/// Of the picture that is shown. A file has others too, as a small one of it, and what all of them are is in one list.
fn shown_colours(meta: &[u8]) -> Described {
    let Some(about) = within(meta, b"iprp") else {
        return Described::Nothing;
    };
    let list: Vec<_> = within(about, b"ipco").map_or(Vec::new(), |all| pieces(all).collect());
    let main = within(meta, b"pitm").and_then(|inside| {
        let mut numbers = Numbers(inside);
        let version = numbers.next(4)? >> 24;
        numbers.either(version > 0, 2)
    });
    let Some(main) = main else {
        return Described::Nothing;
    };
    let of = |items: &[u32]| {
        let all = pieces(about).filter(|(kind, _)| kind == b"ipma");
        let places = all.flat_map(|(_, inside)| belongs(inside, items));
        // They are counted from 1 on.
        let its = places.filter_map(|n| list.get((n as usize).checked_sub(1)?));
        colours(its.copied())
    };
    match of(&[main]) {
        // It may be put together of others, which say it then.
        Described::Nothing => {
            let parts = within(meta, b"iref").map(|inside| parts(inside, main));
            let parts = parts.filter(|parts| !parts.is_empty());
            parts.map_or(Described::Nothing, |parts| of(&parts))
        }
        found => found,
    }
}

/// Which of the list are said of any of these.
fn belongs(inside: &[u8], items: &[u32]) -> Vec<u32> {
    let mut all = Vec::new();
    let mut numbers = Numbers(inside);
    let mut look = || -> Option<()> {
        let how = numbers.next(4)?;
        for _ in 0..numbers.next(4)? {
            let is_one = items.contains(&numbers.either(how >> 24 > 0, 2)?);
            for _ in 0..numbers.next(1)? {
                // The first bit is whether whoever does not know it may show it.
                let wide = how & 1 == 1;
                let place = numbers.either(wide, 1)? & if wide { 0x7FFF } else { 0x7F };
                if is_one {
                    all.push(place);
                }
            }
        }
        None
    };
    let _ = look();
    all
}

/// What that one is put together of.
fn parts(inside: &[u8], main: u32) -> Vec<u32> {
    let wide = inside.first().is_some_and(|version| *version > 0);
    let all = pieces(inside.get(4..).unwrap_or_default()).filter(|(kind, _)| kind == b"dimg");
    let its = all.filter_map(|(_, inside)| {
        let mut numbers = Numbers(inside);
        (numbers.either(wide, 2)? == main).then_some(())?;
        let count = numbers.next(2)?;
        Some((0..count).map_while(move |_| numbers.either(wide, 2)))
    });
    its.flatten().collect()
}

/// A profile says more than the numbers.
fn colours<'a>(all: impl Iterator<Item = ([u8; 4], &'a [u8])>) -> Described {
    let mut found = Described::Nothing;
    for (_, inside) in all.filter(|(kind, _)| kind == b"colr") {
        match inside.split_at_checked(4) {
            Some((b"prof" | b"rICC", profile)) => return Described::Icc(profile.to_vec()),
            Some((b"nclx", [_, primaries, _, transfer, ..])) if found == Described::Nothing => {
                found = coded(*primaries, *transfer);
            }
            _ => {}
        }
    }
    found
}

/// One picture of an icon.
/// <https://learn.microsoft.com/en-us/previous-versions/ms997538(v=msdn.10)>
#[derive(Debug)]
pub struct Icon {
    entry: [u8; 16],
    /// From 1 on.
    pub which: u32,
    pub dots: u64,
    pub bits: u16,
    is_png: bool,
}

const PNG: &[u8] = b"\x89PNG\r\n\x1A\n";

impl Icon {
    fn number(&self, at: usize) -> u64 {
        let [a, b, c, d] = std::array::from_fn(|n| self.entry[at + n]);
        u32::from_le_bytes([a, b, c, d]).into()
    }

    fn size(&self) -> u64 {
        self.number(8)
    }

    /// Whether the file ends within it.
    pub fn is_cut(&self, input: &Input) -> bool {
        self.number(12) + self.size() > input.size()
    }

    /// A file with only this in it: a PNG as it is, and of others an icon.
    pub fn alone(&self, input: &mut Input) -> Result<(Format, Vec<u8>), Fault> {
        // More than any that is an icon.
        const MOST: u64 = 32 << 20;
        let from = self.number(12);
        let there = input.size().saturating_sub(from);
        let mut bytes = at(input, from, self.size().min(MOST).min(there) as usize)?;
        if self.is_png {
            return Ok((Format::Png, bytes));
        }
        let mut all = b"\0\0\x01\0\x01\0".to_vec();
        all.extend(&self.entry[..12]);
        all.extend(22_u32.to_le_bytes());
        all.append(&mut bytes);
        Ok((Format::Ico, all))
    }
}

/// The pictures of an icon, as its list has them.
pub fn icons(input: &mut Input) -> Result<Vec<Icon>, Fault> {
    let list = listed(input.head());
    let mut all = Vec::new();
    for (n, entry) in (1..).zip(list) {
        let mut one = Icon {
            entry,
            which: n,
            dots: 0,
            bits: u16::from_le_bytes([entry[6], entry[7]]),
            is_png: false,
        };
        if one.bits == 0 && entry[2] > 0 {
            one.bits = u32::from(entry[2]).next_power_of_two().ilog2() as u16;
        }
        // What is larger than the list can say, it says of itself.
        let begins = at(input, one.number(12), 24)?;
        one.is_png = begins.starts_with(PNG);
        let long = |at: usize| begins.get(at..).and_then(<[u8]>::first_chunk::<4>);
        let (width, height) = if one.is_png {
            let long = |at| long(at).map_or(0, |b| u32::from_be_bytes(*b));
            (long(16), long(20))
        } else {
            let long = |at| long(at).map_or(0, |b| u32::from_le_bytes(*b));
            // With what can be seen through below it.
            (long(4), long(8) / 2)
        };
        one.dots = u64::from(width) * u64::from(height);
        all.push(one);
    }
    Ok(all)
}

fn listed(head: &[u8]) -> Vec<[u8; 16]> {
    let count = head.get(4..).and_then(<[u8]>::first_chunk);
    let count = count.map_or(0, |c| u16::from_le_bytes(*c).into());
    let entries = head.get(6..).unwrap_or_default().as_chunks::<16>().0;
    entries.iter().take(count).copied().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(kind: &[u8; 4], inside: &[u8]) -> Vec<u8> {
        let mut all = (inside.len() as u32 + 8).to_be_bytes().to_vec();
        all.extend(kind);
        all.extend(inside);
        all
    }

    #[test]
    fn colours_are_found_among_the_rest_and_a_profile_counts_first() {
        let numbers = boxed(b"colr", b"nclx\0\x09\0\x10\0\x09\x80");
        let screen = boxed(b"colr", b"nclx\0\x01\0\x0D\0\x06\x80");
        let profile = boxed(b"colr", b"profPROFILE");
        let other = boxed(b"ispe", &[0; 12]);
        let bright = Described::Coded {
            primaries: 9,
            transfer: 16,
        };
        let colours = |all: &[u8]| colours(pieces(all));
        assert_eq!(colours(&[&other[..], &numbers].concat()), bright);
        assert_eq!(colours(&screen), Described::Nothing);
        let both = [&numbers[..], &other, &profile].concat();
        assert_eq!(colours(&both), Described::Icc(b"PROFILE".to_vec()));
        for n in 0..both.len() {
            colours(&both[..n]);
        }
        // One that is longer than there is, one without an inside, and one that would never end.
        assert_eq!(colours(b"\0\0\0\x07colr"), Described::Nothing);
        assert_eq!(colours(b"\xFF\xFF\xFF\xFFcolrnclx\0\x09\0\x10"), bright);
        assert_eq!(colours(b"\0\0\0\0colr"), Described::Nothing);
    }

    #[test]
    fn the_colours_are_those_of_the_picture_that_is_shown() {
        let list = [
            boxed(b"colr", b"profSMALL"),
            boxed(b"ispe", &[0; 12]),
            boxed(b"colr", b"nclx\0\x09\0\x10\0\x09\x80"),
        ]
        .concat();
        let meta = |main: u8, wide: bool, parts: &[u8]| {
            let belongs: &[u8] = if wide {
                // 1: the size. 2: the small one's. 3: the numbers.
                &[
                    1, 0, 0, 1, 0, 0, 0, 3, 0, 0, 0, 1, 1, 0, 2, 0, 0, 0, 2, 1, 0x80, 1, 0, 0, 0,
                    3, 2, 0, 2, 0x80, 3,
                ]
            } else {
                &[
                    0, 0, 0, 0, 0, 0, 0, 3, 0, 1, 1, 2, 0, 2, 1, 0x81, 0, 3, 2, 2, 0x83,
                ]
            };
            let about = [boxed(b"ipco", &list), boxed(b"ipma", belongs)].concat();
            let made = [&[0, main, 0, parts.len() as u8 / 2][..], parts].concat();
            [
                boxed(b"pitm", &[0, 0, 0, 0, 0, main]),
                boxed(b"iref", &[&[0; 4][..], &boxed(b"dimg", &made)].concat()),
                boxed(b"iprp", &about),
            ]
            .concat()
        };
        let bright = Described::Coded {
            primaries: 9,
            transfer: 16,
        };
        let small = Described::Icc(b"SMALL".to_vec());
        for wide in [false, true] {
            assert_eq!(shown_colours(&meta(1, wide, &[])), Described::Nothing);
            assert_eq!(shown_colours(&meta(2, wide, &[])), small);
            assert_eq!(shown_colours(&meta(3, wide, &[])), bright);
            // Put together of the third.
            assert_eq!(shown_colours(&meta(1, wide, &[0, 3])), bright);
            let whole = meta(1, wide, &[0, 3]);
            for n in 0..whole.len() {
                shown_colours(&whole[..n]);
            }
        }
    }

    #[test]
    fn what_is_behind_the_list_of_an_icon_is_not_in_it() {
        let mut head = b"\0\0\x01\0\x03\0".to_vec();
        head.extend([7; 16 * 5]);
        assert_eq!(listed(&head).len(), 3);
        assert_eq!(listed(&head[..30]).len(), 1);
        assert!(listed(b"\0\0").is_empty());
    }
}

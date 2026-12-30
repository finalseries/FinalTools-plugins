//! What is done with a picture's own bytes: its size, a small JPEG of it for the panel, and the prompt written into a
//! PNG or JPEG and read back, so a picture dropped on the panel later can be gone on with.
//!
//! The prompt goes in as an XMP packet holding one JSON object. The packet's building and reading are ported from
//! ima2-gen (<https://github.com/lidge-ai/ima2-gen>, commit 37592256f03469cb8ee1065ebca2764ef20a125b),
//! `lib/imageMetadata.ts`. Copyright (c) 2026 Jun. MIT licence, see `LICENSE-ima2` beside this crate's `Cargo.toml`.
//! ima2-gen has its image library write the file anew; here the packet is one more `iTXt` chunk after a PNG's `IHDR`, or
//! one more `APP1` segment among those a JPEG starts with, or a part of the packet the JPEG has already; every other byte
//! stays as the service sent it.

use std::io::Cursor;
use std::ops::Range;

use image::codecs::jpeg::{JpegDecoder, JpegEncoder};
use image::metadata::Orientation;
use image::ImageDecoder;
use serde::{Deserialize, Serialize};

const SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const XMP_KEYWORD: &[u8] = b"XML:com.adobe.xmp";
/// What an `APP1` segment with an XMP packet starts with.
const XMP_SEGMENT: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const SCHEMA: &str = "finaltools.imagegen.v1";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const NAMESPACE: &str = "https://github.com/finalseries/FinalTools-plugins/ns/imagegen/1.0/";
/// The packet's JSON at most, in bytes; more is not read either.
const MAX_JSON: usize = 256 * 1024;

/// The longer side of the panel's small picture.
pub const THUMB_SIDE: u32 = 320;
/// The longer side of the picture shown large.
pub const LARGE_SIDE: u32 = 1024;
const SMALL_QUALITY: u8 = 70;
/// Pixels of a JPEG decoded at most: a 4K picture's and some more.
const MAX_PIXELS: u64 = 64 << 20;

/// What made a picture.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    pub prompt: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub size: String,
    #[serde(default)]
    pub quality: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<u64>,
}

#[derive(Serialize, Deserialize)]
struct Packet {
    schema: String,
    #[serde(flatten)]
    origin: Origin,
}

/// The chunks of a PNG after its signature, as (type, data, offset of the chunk's end); ends at the first one that
/// does not fit the file.
fn chunks(png: &[u8]) -> impl Iterator<Item = (&[u8], &[u8], usize)> {
    let mut at = if png.starts_with(SIGNATURE) {
        SIGNATURE.len()
    } else {
        png.len()
    };
    std::iter::from_fn(move || {
        let head = png.get(at..at.checked_add(8)?)?;
        let length = u32::from_be_bytes(head[..4].try_into().ok()?) as usize;
        let start = at + 8;
        let end = start.checked_add(length)?;
        let data = png.get(start..end)?;
        png.get(end..end.checked_add(4)?)?;
        at = end + 4;
        Some((&head[4..8], data, at))
    })
}

/// The segments a JPEG starts with, up to its first scan, as (marker, data, offset of the segment's start, and of its
/// end); ends at the first one that does not fit the file.
fn segments(jpeg: &[u8]) -> impl Iterator<Item = (u8, &[u8], usize, usize)> {
    let mut at = if jpeg.starts_with(&[0xff, 0xd8]) {
        2
    } else {
        jpeg.len()
    };
    std::iter::from_fn(move || {
        // Any number of 0xff may fill the place before a marker.
        let mut start = at;
        while jpeg.get(start..start + 2)? == [0xff, 0xff] {
            start += 1;
        }
        let [0xff, marker, a, b] = *jpeg.get(start..)?.first_chunk::<4>()? else {
            return None;
        };
        // A scan's start, the picture's end, and markers that have no length.
        if matches!(marker, 0x00 | 0x01 | 0xd0..=0xda) {
            return None;
        }
        let end = start + 2 + usize::from(u16::from_be_bytes([a, b]));
        let data = jpeg.get(start + 4..end)?;
        at = end;
        Some((marker, data, start, end))
    })
}

/// Reject truncated references without decoding the pixels or changing what is saved from a service.
pub fn complete(bytes: &[u8]) -> bool {
    if bytes.starts_with(b"RIFF") {
        let Some(length) = bytes.get(4..8).and_then(|n| n.try_into().ok()) else {
            return false;
        };
        let length = u32::from_le_bytes(length) as usize;
        return length > 12 && length <= bytes.len().saturating_sub(8);
    }
    if size(bytes).is_none() {
        return false;
    }
    if bytes.starts_with(SIGNATURE) {
        let mut parts = chunks(bytes);
        return parts.any(|(kind, data, _)| kind == b"IDAT" && !data.is_empty())
            && parts.any(|(kind, _, _)| kind == b"IEND");
    }
    // A JPEG usually ends at EOI, but we also accept trailing data.
    const EOI: [u8; 2] = [0xff, 0xd9];
    bytes.ends_with(&EOI) || bytes.windows(2).any(|pair| pair == EOI)
}

/// A PNG's or JPEG's width and height, from its header, the way up it is to be seen.
pub fn size(picture: &[u8]) -> Option<(u32, u32)> {
    if picture.starts_with(&[0xff, 0xd8]) {
        let mut decoder = JpegDecoder::new(Cursor::new(picture)).ok()?;
        let (width, height) = decoder.dimensions();
        let on_its_side = matches!(
            decoder.orientation(),
            Ok(Orientation::Rotate90
                | Orientation::Rotate270
                | Orientation::Rotate90FlipH
                | Orientation::Rotate270FlipH)
        );
        let seen = if on_its_side {
            (height, width)
        } else {
            (width, height)
        };
        return (width > 0 && height > 0).then_some(seen);
    }
    let (kind, data, _) = chunks(picture).next()?;
    if kind != b"IHDR" || data.len() != 13 {
        return None;
    }
    let number =
        |at: usize| u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
    let (width, height) = (number(0), number(4));
    (width > 0 && height > 0).then_some((width, height))
}

fn crc(parts: [&[u8]; 2]) -> u32 {
    let mut c = u32::MAX;
    for b in parts.into_iter().flatten() {
        c ^= u32::from(*b);
        for _ in 0..8 {
            c = if c & 1 == 1 {
                c >> 1 ^ 0xedb8_8320
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// A value with what its references stand for: XML's five names and the numbers of characters. Any other stays as it is.
fn xml_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // As far as one can go on, which is not past the next `&`: nothing is looked through twice.
        let ends = rest[1..].find(|c: char| !c.is_ascii_alphanumeric() && c != '#');
        let ends = ends
            .map(|end| 1 + end)
            .filter(|end| rest[*end..].starts_with(';'));
        let named = ends.and_then(|end| {
            let (name, after) = (&rest[1..end], &rest[end + 1..]);
            let number = |digits: &str, base| {
                let plain = digits.bytes().all(|b| b.is_ascii_hexdigit());
                let code = plain.then(|| u32::from_str_radix(digits, base).ok())??;
                char::from_u32(code)
            };
            let c = match name {
                "quot" => '"',
                "apos" => '\'',
                "lt" => '<',
                "gt" => '>',
                "amp" => '&',
                _ => match name.strip_prefix("#x") {
                    Some(digits) => number(digits, 16)?,
                    None => number(name.strip_prefix('#')?, 10)?,
                },
            };
            Some((c, after))
        });
        let (c, after) = named.unwrap_or(('&', &rest[1..]));
        out.push(c);
        rest = after;
    }
    out + rest
}

/// The origin as it stands between the quotes of an XMP attribute.
fn attribute(origin: &Origin) -> Option<String> {
    let json = serde_json::to_string(&Packet {
        schema: SCHEMA.into(),
        origin: origin.clone(),
    })
    .ok()?;
    (json.len() <= MAX_JSON).then(|| xml_escape(&json))
}

/// What of an XMP packet is this plug-in's, where `prefix` is RDF's (as "" when it needs none).
fn description(prefix: &str, attribute: &str) -> String {
    let colon = if prefix.is_empty() { "" } else { ":" };
    // Not RDF's: declared anew on the element, it would name the element too.
    let own = if prefix == "ftig" { "ftimg" } else { "ftig" };
    format!(
        "<{prefix}{colon}Description xmlns:{own}=\"{NAMESPACE}\" {own}:Generation=\"{attribute}\"/>"
    )
}

fn xmp(description: &str) -> String {
    format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"{RDF}\">{description}</rdf:RDF></x:xmpmeta><?xpacket end=\"w\"?>"
    )
}

/// The only blanks inside a tag of XML.
const BLANKS: [char; 4] = [' ', '\t', '\r', '\n'];

/// Whether `name` is one of XML with namespaces: a word, or two with a colon between them.
fn is_name(name: &str) -> bool {
    let first = |c: char| {
        matches!(c, 'A'..='Z' | '_' | 'a'..='z' | '\u{c0}'..='\u{d6}' | '\u{d8}'..='\u{f6}' | '\u{f8}'..='\u{2ff}'
            | '\u{370}'..='\u{37d}' | '\u{37f}'..='\u{1fff}' | '\u{200c}' | '\u{200d}' | '\u{2070}'..='\u{218f}'
            | '\u{2c00}'..='\u{2fef}' | '\u{3001}'..='\u{d7ff}' | '\u{f900}'..='\u{fdcf}' | '\u{fdf0}'..='\u{fffd}'
            | '\u{10000}'..='\u{effff}')
    };
    let later = |c: char| {
        first(c)
            || matches!(c, '-' | '.' | '0'..='9' | '\u{b7}' | '\u{300}'..='\u{36f}' | '\u{203f}' | '\u{2040}')
    };
    let word = |w: &str| w.starts_with(first) && w.chars().all(later);
    match name.split_once(':') {
        Some((prefix, own)) => word(prefix) && word(own),
        None => word(name),
    }
}

/// A tag's name, its attributes as (name, where the value is with its quotes), and what follows the tag. None for one that
/// is not well formed.
type Tag<'a> = (&'a str, Vec<(&'a str, Range<usize>)>, usize);

fn tag(xml: &str, start: usize) -> Option<Tag<'_>> {
    let word = |from: usize| {
        let ends = |c: char| BLANKS.contains(&c) || matches!(c, '=' | '>' | '/');
        from + xml[from..].find(ends).unwrap_or(0)
    };
    let past_blanks = |from: usize| xml.len() - xml[from..].trim_start_matches(BLANKS).len();
    let mut at = word(start);
    let name = &xml[start..at];
    let mut attributes: Vec<(&str, Range<usize>)> = Vec::new();
    loop {
        let before = at;
        at = past_blanks(at);
        if xml[at..].starts_with(['/', '>']) {
            return is_name(name).then_some((name, attributes, at));
        }
        let end = word(at);
        let own = &xml[at..end];
        if at == before || !is_name(own) || attributes.iter().any(|(n, _)| *n == own) {
            return None;
        }
        let equals = past_blanks(end);
        let from = past_blanks(equals + xml[equals..].strip_prefix('=').map(|_| 1)?);
        let quote = xml[from..]
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\''))?;
        let to = from + 2 + xml[from + 1..].find(quote)?;
        if xml[from..to].contains('<') {
            return None;
        }
        attributes.push((own, from..to));
        at = to;
    }
}

/// What of an XMP packet matters here.
#[derive(Default)]
struct Found<'a> {
    /// The values of this plug-in's attribute, with their quotes: those whose name means it where they stand, whatever prefix
    /// another program gave it.
    values: Vec<Range<usize>>,
    /// Where the last `RDF` of RDF's own ends, before its end tag, and its prefix, whatever it is.
    end: Option<(usize, &'a str)>,
}

/// Reads an XMP packet. None when it is not well formed, or has what is this plug-in's in another form.
fn read_xmp(xml: &str) -> Option<Found<'_>> {
    // The prefixes declared around the place read, none (as "") for the elements without one, each with what it stands for;
    // and the elements that are open, each with how many of those there were before it, and the prefix of an `RDF`.
    let mut prefixes: Vec<(&str, String)> = Vec::new();
    let mut open: Vec<(&str, usize, Option<&str>)> = Vec::new();
    let mut found = Found::default();
    let mut at = 0;
    while let Some(next) = xml[at..].find('<') {
        let from = at + next + 1;
        let rest = &xml[from..];
        let passed = [("!--", "-->"), ("![CDATA[", "]]>"), ("?", "?>"), ("!", ">")];
        if let Some((_, end)) = passed.iter().find(|(start, _)| rest.starts_with(start)) {
            at = from + rest.find(end)? + end.len();
            continue;
        }
        if let Some(rest) = rest.strip_prefix('/') {
            let name = rest.split_once('>')?.0;
            let (opened, before, rdf) = open.pop()?;
            if name.trim_end_matches(BLANKS) != opened {
                return None;
            }
            if let Some(prefix) = rdf {
                found.end = Some((from - 1, prefix));
            }
            prefixes.truncate(before);
            at = from + 1 + name.len() + 1;
            continue;
        }
        let (name, attributes, end) = tag(xml, from)?;
        let before = prefixes.len();
        for (name, value) in &attributes {
            let prefix = name.strip_prefix("xmlns:");
            if let Some(prefix) = prefix.or((*name == "xmlns").then_some("")) {
                let namespace = xml_unescape(&xml[value.start + 1..value.end - 1]);
                prefixes.push((prefix, namespace));
            }
        }
        let stands_for = |prefix: &str, namespace: &str| {
            let declared = prefixes.iter().rev().find(|(p, _)| *p == prefix);
            declared.is_some_and(|(_, n)| n == namespace)
        };
        let ours = |prefix: &str, name: &str| name == "Generation" && stands_for(prefix, NAMESPACE);
        let (prefix, own) = name.split_once(':').unwrap_or(("", name));
        if ours(prefix, own) {
            return None;
        }
        let rdf = (own == "RDF" && stands_for(prefix, RDF)).then_some(prefix);
        // An attribute without a prefix is in no namespace.
        for (name, value) in attributes {
            if name.split_once(':').is_some_and(|(p, n)| ours(p, n)) {
                found.values.push(value);
            }
        }
        let closed = xml[end..].starts_with('/');
        if !xml[end + usize::from(closed)..].starts_with('>') {
            return None;
        }
        if closed {
            prefixes.truncate(before);
        } else {
            open.push((name, before, rdf));
        }
        at = end + usize::from(closed) + 1;
    }
    open.is_empty().then_some(found)
}

/// The packet `there` with `attribute` in it: the one written before has it instead of its own, and all else stays as it is.
/// None when there is no place for it, or when more than one is there.
fn merged(there: &[u8], attribute: &str) -> Option<String> {
    let mut packet = std::str::from_utf8(there).ok()?.to_string();
    let found = read_xmp(&packet)?;
    let (place, own) = match &found.values[..] {
        [one] => (one.clone(), format!("\"{attribute}\"")),
        [] => {
            let (end, prefix) = found.end?;
            (end..end, description(prefix, attribute))
        }
        _ => return None,
    };
    packet.replace_range(place, &own);
    Some(packet)
}

/// The PNG or JPEG with `origin` written into it; the bytes as they were when they are neither, when the prompt is longer
/// than a JPEG's segment, or when a JPEG has XMP it cannot be added to: a second packet would hide the first.
pub fn with_origin(picture: Vec<u8>, origin: &Origin) -> Vec<u8> {
    if !picture.starts_with(&[0xff, 0xd8]) {
        return in_png(picture, origin);
    }
    let Some(own) = attribute(origin).filter(|_| size(&picture).is_some()) else {
        return picture;
    };
    let there = segments(&picture)
        .filter(|(marker, ..)| *marker == 0xe1)
        .find_map(|(_, data, start, end)| Some((data.strip_prefix(XMP_SEGMENT)?, start, end)));
    let (xmp, from, to) = if let Some((packet, start, end)) = there {
        let Some(packet) = merged(packet, &own) else {
            return picture;
        };
        (packet, start, end)
    } else {
        // After the segments that have to be the first: JFIF's and Exif's.
        let at = segments(&picture)
            .take_while(|(marker, data, ..)| {
                *marker == 0xe0 || *marker == 0xe1 && data.starts_with(b"Exif\0")
            })
            .last()
            .map_or(2, |(.., end)| end);
        (xmp(&description("rdf", &own)), at, at)
    };
    let Ok(length) = u16::try_from(2 + XMP_SEGMENT.len() + xmp.len()) else {
        return picture;
    };
    let length = length.to_be_bytes();
    let parts = [
        &picture[..from],
        &[0xff, 0xe1],
        &length,
        XMP_SEGMENT,
        xmp.as_bytes(),
        &picture[to..],
    ];
    parts.concat()
}

fn in_png(png: Vec<u8>, origin: &Origin) -> Vec<u8> {
    let Some((b"IHDR", _, after)) = chunks(&png).next() else {
        return png;
    };
    let Some(xmp) = attribute(origin).map(|own| xmp(&description("rdf", &own))) else {
        return png;
    };
    // iTXt: the keyword, a null, not compressed (two zeros), no language and no translated keyword (a null each).
    let mut data = XMP_KEYWORD.to_vec();
    data.extend_from_slice(&[0; 5]);
    data.extend_from_slice(xmp.as_bytes());
    let mut out = Vec::with_capacity(png.len() + data.len() + 12);
    out.extend_from_slice(&png[..after]);
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(b"iTXt");
    out.extend_from_slice(&data);
    out.extend_from_slice(&crc([b"iTXt", &data]).to_be_bytes());
    out.extend_from_slice(&png[after..]);
    out
}

/// Whether a picture's beginning has such a packet, which may be cut off there.
pub fn mentions_origin(beginning: &[u8]) -> bool {
    let has = |what: &[u8]| beginning.windows(what.len()).any(|w| w == what);
    has(NAMESPACE.as_bytes())
}

/// What [`with_origin`] wrote into a picture, if it is there.
pub fn origin(picture: &[u8]) -> Option<Origin> {
    let in_jpeg = segments(picture)
        .filter(|(marker, ..)| *marker == 0xe1)
        .filter_map(|(_, data, ..)| data.strip_prefix(XMP_SEGMENT));
    let in_png = chunks(picture)
        .take_while(|(kind, _, _)| *kind != b"IEND")
        .filter(|(kind, _, _)| *kind == b"iTXt")
        .filter_map(|(_, data, _)| data.strip_prefix(XMP_KEYWORD)?.strip_prefix(&[0; 5]));
    in_jpeg.chain(in_png).find_map(|xmp| {
        let text = std::str::from_utf8(xmp).ok()?;
        let value = read_xmp(text)?.values.first()?.clone();
        let value = &text[value.start + 1..value.end - 1];
        if value.len() > 6 * MAX_JSON {
            return None;
        }
        let packet: Packet = serde_json::from_str(&xml_unescape(value)).ok()?;
        (packet.schema == SCHEMA && !packet.origin.prompt.trim().is_empty())
            .then_some(packet.origin)
    })
}

/// A small JPEG of a PNG or JPEG, at most `side` on its longer side and the way up it is to be seen. None for one that does not decode.
pub fn small(picture: &[u8], side: u32) -> Option<Vec<u8>> {
    if !picture.starts_with(&[0xff, 0xd8]) {
        return small_png(picture, side);
    }
    let mut decoder = JpegDecoder::new(Cursor::new(picture)).ok()?;
    let turned = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return None;
    }
    let whole = image::DynamicImage::from_decoder(decoder).ok()?;
    let mut fitted = if width.max(height) > side {
        whole.thumbnail(side, side)
    } else {
        whole
    };
    fitted.apply_orientation(turned);
    let rgb = fitted.into_rgb8();
    jpeg(&rgb, rgb.width(), rgb.height())
}

fn jpeg(rgb: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, SMALL_QUALITY)
        .encode(rgb, width, height, image::ExtendedColorType::Rgb8)
        .ok()?;
    Some(out)
}

/// A PNG's small JPEG, on white where the picture is transparent. The picture is read a row at a time, so a large one
/// takes no more memory than a small one. None for one that is interlaced, which the services' are not.
fn small_png(png: &[u8], longest: u32) -> Option<Vec<u8>> {
    let mut decoder = png::Decoder::new(Cursor::new(png));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let (width, height, interlaced) = {
        let info = reader.info();
        (info.width, info.height, info.interlaced)
    };
    if interlaced {
        return None;
    }
    let channels = reader.output_color_type().0.samples();
    let longer = width.max(height);
    let fit = |side: u32| {
        if longer <= longest {
            side
        } else {
            ((u64::from(side) * u64::from(longest) / u64::from(longer)) as u32).max(1)
        }
    };
    let (tw, th) = (fit(width), fit(height));
    let mut out = Vec::with_capacity(tw as usize * th as usize * 3);
    if longer <= longest {
        for _ in 0..height {
            let row = reader.next_row().ok()??;
            if channels == 3 {
                out.extend_from_slice(row.data());
            } else {
                for pixel in row.data().chunks_exact(channels) {
                    out.extend(on_white(pixel)?.map(|v| v as u8));
                }
            }
        }
        return jpeg(&out, tw, th);
    }

    let columns: Vec<_> = spans(width, tw).collect();
    let mut sums = vec![[0u32; 3]; tw as usize];
    for rows in spans(height, th) {
        for _ in 0..rows {
            let row = reader.next_row().ok()??;
            let data = row.data();
            match channels {
                1 => add_png_row(data.as_chunks::<1>().0, &columns, &mut sums),
                2 => add_png_row(data.as_chunks::<2>().0, &columns, &mut sums),
                3 => add_png_row(data.as_chunks::<3>().0, &columns, &mut sums),
                4 => add_png_row(data.as_chunks::<4>().0, &columns, &mut sums),
                _ => return None,
            }?;
        }
        for (&cols, sum) in columns.iter().zip(&mut sums) {
            let count = (cols * rows).max(1);
            out.extend(sum.map(|v| (v / count) as u8));
            *sum = [0; 3];
        }
    }
    jpeg(&out, tw, th)
}

/// The number of source pixels along one axis for each output pixel. Mapping x to floor(x * target / source)
/// puts the first pixel of group i at ceil(i * source / target).
fn spans(source: u32, target: u32) -> impl Iterator<Item = u32> {
    let start = move |i: u32| (u64::from(i) * u64::from(source)).div_ceil(u64::from(target)) as u32;
    (0..target).map(move |i| start(i + 1) - start(i))
}

fn add_png_row<const N: usize>(
    mut pixels: &[[u8; N]],
    columns: &[u32],
    sums: &mut [[u32; 3]],
) -> Option<()> {
    for (&cols, sum) in columns.iter().zip(sums) {
        let (run, rest) = pixels.split_at_checked(cols as usize)?;
        pixels = rest;
        for pixel in run {
            let [r, g, b] = on_white(pixel)?;
            sum[0] += r;
            sum[1] += g;
            sum[2] += b;
        }
    }
    Some(())
}

fn on_white(pixel: &[u8]) -> Option<[u32; 3]> {
    let (rgb, a) = match *pixel {
        [v] => ([v; 3], 255),
        [v, a] => ([v; 3], a),
        [r, g, b] => ([r, g, b], 255),
        [r, g, b, a] => ([r, g, b], a),
        _ => return None,
    };
    Some(rgb.map(|v| {
        if a == 255 {
            u32::from(v)
        } else {
            (u32::from(v) * u32::from(a) + 255 * (255 - u32::from(a))) / 255
        }
    }))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A picture whose left half is red and whose right half is see-through black.
    pub(crate) fn png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, width, height);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let pixels: Vec<u8> = (0..height)
            .flat_map(|_| {
                (0..width).flat_map(|x| {
                    if x < width / 2 {
                        [200, 0, 0, 255]
                    } else {
                        [0, 0, 0, 0]
                    }
                })
            })
            .collect();
        e.write_header().unwrap().write_image_data(&pixels).unwrap();
        out
    }

    fn made() -> Origin {
        Origin {
            prompt: "<猫> & \"狗\" &quot;\n二行".into(),
            model: "m".into(),
            size: "auto".into(),
            quality: "low".into(),
            created: Some(9),
        }
    }

    #[test]
    fn the_prompt_written_into_a_png_is_read_back_and_the_picture_is_untouched() {
        let plain = png(64, 48);
        assert_eq!(origin(&plain), None);
        let written = with_origin(plain.clone(), &made());
        assert_eq!(origin(&written), Some(made()));
        let added = written.len() - plain.len();
        assert_eq!(
            [&written[..33], &written[33 + added..]].concat(),
            plain,
            "one chunk after IHDR, nothing else"
        );
        // The decoder checks the new chunk's CRC and finds the packet under XMP's own keyword.
        let reader = png::Decoder::new(Cursor::new(&written))
            .read_info()
            .unwrap();
        let text = &reader.info().utf8_text[0];
        assert_eq!(text.keyword, "XML:com.adobe.xmp");
        assert!(text.get_text().unwrap().contains("ftig:Generation"));
        assert!(small(&written, THUMB_SIDE).is_some());
    }

    /// A JPEG as an encoder writes one: JFIF's segment first.
    pub(crate) fn jpg(width: u32, height: u32) -> Vec<u8> {
        jpeg(
            &[200, 0, 0].repeat((width * height) as usize),
            width,
            height,
        )
        .unwrap()
    }

    #[test]
    fn a_jpeg_reference_needs_a_readable_header_and_an_end_marker() {
        let mut bytes = jpg(12, 6);
        assert!(complete(&bytes));
        assert!(!complete(&bytes[..bytes.len() - 1]));
        bytes.extend_from_slice(b"trailing data");
        assert!(complete(&bytes));
        assert!(!complete(&[0xff, 0xd8, 0xff, 0xd9]));
    }

    #[test]
    fn a_jpeg_has_the_prompt_in_a_segment_of_its_own() {
        let plain = jpg(1200, 600);
        assert_eq!((origin(&plain), size(&plain)), (None, Some((1200, 600))));
        let written = with_origin(plain.clone(), &made());
        assert_eq!(origin(&written), Some(made()));
        let added = written.len() - plain.len();
        let (marker, _, _, first) = segments(&plain).next().unwrap();
        assert_eq!(marker, 0xe0, "JFIF's stays the first");
        assert_eq!(
            [&written[..first], &written[first + added..]].concat(),
            plain
        );
        assert_eq!(size(&written), Some((1200, 600)));
        for (side, fitted) in [(THUMB_SIDE, (320, 160)), (LARGE_SIDE, (1024, 512))] {
            assert_eq!(size(&small(&written, side).unwrap()), Some(fitted));
        }
        assert_eq!(size(&small(&jpg(10, 4), 320).unwrap()), Some((10, 4)));
        let long = Origin {
            prompt: "长".repeat(30_000),
            ..made()
        };
        assert_eq!(
            with_origin(plain.clone(), &long),
            plain,
            "longer than a segment"
        );
        for cut in 0..written.len().min(4_000) {
            let _ = (origin(&written[..cut]), size(&written[..cut]));
        }
    }

    /// A JPEG with this put in after its JFIF segment.
    fn jpg_with(parts: &[&[u8]]) -> Vec<u8> {
        let plain = jpg(120, 60);
        let (.., first) = segments(&plain).next().unwrap();
        [&plain[..first], &parts.concat(), &plain[first..]].concat()
    }

    fn app1(data: &[u8]) -> Vec<u8> {
        let length = (data.len() as u16 + 2).to_be_bytes();
        [&[0xff, 0xe1], &length[..], data].concat()
    }

    /// Exif that says how the picture is turned and nothing else.
    fn exif(turned: u8) -> Vec<u8> {
        let tiff = [
            &b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0"[..],
            &[turned, 0, 0, 0, 0, 0, 0, 0],
        ];
        app1(&tiff.concat())
    }

    #[test]
    fn bytes_that_fill_before_a_marker_are_passed_over() {
        let filled = jpg_with(&[&[0xff, 0xff], &exif(1)]);
        let written = with_origin(filled.clone(), &made());
        assert_eq!(origin(&written), Some(made()));
        let markers: Vec<u8> = segments(&written).map(|(marker, ..)| marker).collect();
        assert_eq!(markers[..3], [0xe0, 0xe1, 0xe1], "after JFIF's and Exif's");
        assert!(segments(&written).nth(1).unwrap().1.starts_with(b"Exif"));
        assert!(small(&written, THUMB_SIDE).is_some());
        let again = jpg_with(&[
            &[0xff, 0xff, 0xff],
            &app1(
                &[
                    XMP_SEGMENT,
                    xmp(&description("rdf", &attribute(&made()).unwrap())).as_bytes(),
                ]
                .concat(),
            ),
        ]);
        assert_eq!(origin(&again), Some(made()));
    }

    #[test]
    fn a_jpeg_cut_off_is_left_alone() {
        for cut in [&b"\xff\xd8"[..], b"\xff\xd8\xff\xe0", &jpg(12, 6)[..30]] {
            assert_eq!(with_origin(cut.to_vec(), &made()), cut);
        }
    }

    #[test]
    fn xmp_that_is_there_is_added_to_and_stays() {
        let theirs = format!("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"{RDF}\"><rdf:Description about=\"\"/></rdf:RDF></x:xmpmeta>");
        let picture = jpg_with(&[&app1(&[XMP_SEGMENT, theirs.as_bytes()].concat())]);
        let packets = |p: &[u8]| -> Vec<String> {
            segments(p)
                .filter_map(|(_, data, ..)| data.strip_prefix(XMP_SEGMENT))
                .map(|x| String::from_utf8(x.to_vec()).unwrap())
                .collect()
        };
        let once = with_origin(picture.clone(), &made());
        let other = Origin {
            prompt: "另一句 /> 话".into(),
            ..made()
        };
        for (written, wanted) in [
            (once.clone(), made()),
            (with_origin(once.clone(), &other), other.clone()),
            (
                with_origin(with_origin(jpg(8, 8), &made()), &made()),
                made(),
            ),
        ] {
            assert_eq!(origin(&written), Some(wanted));
            let all = packets(&written);
            assert_eq!(all.len(), 1);
            assert_eq!(all[0].matches("ftig:Generation").count(), 1);
            assert!(small(&written, THUMB_SIDE).is_some());
        }
        assert!(packets(&once)[0].contains("<rdf:Description about=\"\"/>"));
        // Another program put more around it, in another order and on other lines, or under another name, or declared it
        // further out: only the prompt changes.
        let packet = |outer: &str, inner: &str| {
            format!("<?xpacket begin=\"\"?><!-- <a --><rdf:RDF xmlns:rdf=\"{RDF}\"{outer}><rdf:Description rdf:about=\"\"\n {inner}\n dc:title='a > \"b\"'><dc:x/>y</rdf:Description></rdf:RDF>")
        };
        let rewritten =
            |packet: &str| jpg_with(&[&app1(&[XMP_SEGMENT, packet.as_bytes()].concat())]);
        let own = |o: &Origin| format!("\"{}\"", attribute(o).unwrap());
        let ours = format!(" xmlns:ftig=\"{NAMESPACE}\"");
        type Form<'a> = &'a dyn Fn(&str) -> String;
        let forms: [Form; 4] = [
            &|own| packet("", &format!("dc:a=\"1\"{ours} ftig:Generation={own}")),
            &|own| packet("", &format!("ftig:Generation={own}{ours}")),
            &|own| packet(&ours, &format!("ftig:Generation = {own}")).replace(" = ", "="),
            &|own| {
                packet(
                    &ours.replace("ftig", "own"),
                    &format!(
                        "xmlns:ftig=\"other\" ftig:Generation=\"theirs\" own:Generation={own}"
                    ),
                )
            },
        ];
        for form in forms {
            let picture = rewritten(&form(&own(&made())));
            assert_eq!(origin(&picture), Some(made()));
            assert_eq!(packets(&with_origin(picture, &other)), [form(&own(&other))]);
        }
        // Declared and not used, or what is used is another's: there is room for ours, and theirs stays.
        for theirs in [
            packet(&ours, ""),
            packet(&ours, "xftig:Generation=\"theirs\""),
            packet(&ours, "xmlns:ftig=\"other\" ftig:Generation=\"theirs\""),
            packet("", "") + "<!-- </rdf:RDF> --><?xpacket end=\"w\"?>",
            packet("", "").replace("<dc:x/>", "<Generation xmlns=\"other\">a</Generation>"),
        ] {
            let written = with_origin(rewritten(&theirs), &other);
            assert_eq!(origin(&written), Some(other.clone()));
            assert_eq!(
                packets(&written)[0].replace(&description("rdf", &attribute(&other).unwrap()), ""),
                theirs
            );
        }
        // RDF under another prefix, or under none: ours goes in under the same.
        for prefix in ["r", "", "ftig"] {
            let (colon, before) = if prefix.is_empty() {
                ("", "")
            } else {
                (":", prefix)
            };
            let theirs = packet("", "")
                .replace("xmlns:rdf", &format!("xmlns{colon}{before}"))
                .replace("rdf:", &format!("{before}{colon}"));
            let written = with_origin(rewritten(&theirs), &other);
            assert_eq!(origin(&written), Some(other.clone()), "{theirs}");
            let own = description(prefix, &attribute(&other).unwrap());
            assert!(!own.contains(&format!("xmlns:{prefix}=")));
            assert_eq!(packets(&written)[0].replace(&own, ""), theirs);
        }
        // A namespace may have characters of it written as numbers.
        for hash in ["&#35;", "&#x23;"] {
            let theirs = packet("", "").replace("-ns#", &format!("-ns{hash}"));
            let written = with_origin(rewritten(&theirs), &other);
            assert_eq!(origin(&written), Some(other.clone()), "{theirs}");
        }
        // Ours is found also where its namespace is written so: it is not put in a second time.
        let long = NAMESPACE.replace("ns/", "ns&#00000000000000000047;");
        let theirs = packet("", &format!("ftig:Generation={}{ours}", own(&made())));
        let theirs = theirs.replace(NAMESPACE, &long).replace("-ns#", "-ns&#35;");
        let written = with_origin(rewritten(&theirs), &other);
        assert_eq!(origin(&written), Some(other.clone()));
        assert_eq!(packets(&written)[0].matches("Generation").count(), 1);
        // Two of them, ours as an element, or no XML at all: which is meant is not known, so the picture stays as it is.
        for unclear in [
            packet(&ours, "ftig:Generation=\"a\"")
                .replace("<dc:x/>", "<dc:x ftig:Generation=\"b\"/>"),
            packet(&ours, "").replace("<dc:x/>", "<ftig:Generation>a</ftig:Generation>"),
            packet(&ours, "ftig:Generation=a"),
            packet("", "").replace("</rdf:Description>", ""),
            packet("", "").replace("</rdf:Description>", "</rdf:Other>"),
            packet("", "").replace("</rdf:RDF>", "</rdf:RDF\u{a0}>"),
            packet("", "").replace("<dc:x/>", "<dc:x\u{a0}y></dc:x\u{a0}y>"),
            packet("", "").replace("<dc:x/>", "<dc:x:y/>"),
            packet("", "").replace("<dc:x/>", "<1/>"),
            packet("", "").replace(RDF, "something else"),
            packet("", "\u{a0}dc:b=\"1\""),
            packet("", "dc:b=\"1\" dc:b=\"2\""),
            packet("", "dc:b=\"1\"dc:c=\"2\""),
            packet("", "dc:b=\"<\""),
            packet("", "").replace("<dc:x/>", &format!("<Generation xmlns=\"{NAMESPACE}\"/>")),
            packet("", "").replace(
                "<dc:x/>",
                &format!("<x xmlns=\"{NAMESPACE}\"><Generation>a</Generation></x>"),
            ),
        ] {
            let picture = rewritten(&unclear);
            assert_eq!(with_origin(picture.clone(), &other), picture, "{unclear}");
        }
        // XMP of a form it cannot be put into: nothing is hidden behind a second packet.
        let odd = jpg_with(&[&app1(&[XMP_SEGMENT, b"<x/>"].concat())]);
        assert_eq!(with_origin(odd.clone(), &made()), odd);
    }

    #[test]
    fn references_are_read_once() {
        for (written, read) in [
            ("&lt;a b=&quot;1&quot;&gt; &apos;", "<a b=\"1\"> '"),
            ("&amp;lt; &#38;gt; &#x4F60;&#22909;", "&lt; &gt; 你好"),
            ("&#0000000000000000000035;&#x00000000000000000023;", "##"),
            ("&#99999999999999999999;", "&#99999999999999999999;"),
            (
                "a & b &c; &#; &#x; &#xD800; &#+5; &",
                "a & b &c; &#; &#x; &#xD800; &#+5; &",
            ),
        ] {
            assert_eq!(xml_unescape(written), read);
        }
        let odd = "a&\"<>'&amp;#35;";
        assert_eq!(xml_unescape(&xml_escape(odd)), odd);
        for part in ["&", "&#0", "&a"] {
            let many = part.repeat(1_000_000);
            assert_eq!(xml_unescape(&many), many);
        }
    }

    #[test]
    fn a_picture_that_is_turned_is_shown_the_way_up_it_is() {
        for (turned, shown) in [
            (1, (120, 60)),
            (3, (120, 60)),
            (6, (60, 120)),
            (5, (60, 120)),
            (8, (60, 120)),
        ] {
            let picture = jpg_with(&[&exif(turned)]);
            assert_eq!(size(&small(&picture, THUMB_SIDE).unwrap()), Some(shown));
            assert_eq!(size(&picture), Some(shown), "and its file is named so");
        }
    }

    #[test]
    fn what_is_no_picture_or_not_ours_is_left_alone() {
        assert_eq!(with_origin(b"GIF89a".to_vec(), &made()), b"GIF89a");
        assert_eq!(with_origin(SIGNATURE.to_vec(), &made()), SIGNATURE);
        assert_eq!(
            origin(b"\x89PNG\r\n\x1a\n\xff\xff\xff\xffiTXt"),
            None,
            "a length past the end"
        );
        let mut other = with_origin(png(8, 8), &made());
        let at = other
            .windows(SCHEMA.len())
            .position(|w| w == SCHEMA.as_bytes())
            .unwrap();
        other[at] = b'x';
        assert_eq!(origin(&other), None, "another program's packet");
        for cut in 0..other.len() {
            let _ = (
                origin(&other[..cut]),
                size(&other[..cut]),
                small(&other[..cut], THUMB_SIDE),
            );
        }
        assert_eq!(size(&other), Some((8, 8)));
        assert_eq!(size(b""), None);
    }

    #[test]
    fn png_spans_group_the_same_pixels_as_scaling_each_coordinate() {
        for source in 1..=64 {
            for target in 1..=source {
                let mut counts = vec![0; target as usize];
                for x in 0..source {
                    counts[(x * target / source) as usize] += 1;
                }
                assert_eq!(spans(source, target).collect::<Vec<_>>(), counts);
            }
        }
    }

    #[test]
    fn an_indexed_png_is_put_on_white_before_averaging() {
        let mut bytes = Vec::new();
        let mut e = png::Encoder::new(&mut bytes, 3, 3);
        e.set_color(png::ColorType::Indexed);
        e.set_palette(&[0, 127, 255, 8, 9, 10, 1, 2, 3][..]);
        e.set_trns(&[128, 0, 255][..]);
        e.write_header()
            .unwrap()
            .write_image_data(&[0, 1, 2, 2, 0, 1, 0, 1, 2])
            .unwrap();

        let (a, b, c) = ([127, 190, 255], [255; 3], [1, 2, 3]);
        let full = [a, b, c, c, a, b, a, b, c];
        assert_eq!(small(&bytes, 3), jpeg(full.as_flattened(), 3, 3));
        // Groups of 2 and 1 on each axis, with the mean rounded down.
        let fitted = [[127, 159, 192], [128, 128, 129], [191, 222, 255], c];
        assert_eq!(small(&bytes, 2), jpeg(fitted.as_flattened(), 2, 2));
    }

    #[test]
    fn a_thumbnail_keeps_the_shape_and_shows_transparency_as_white() {
        let jpeg = small(&png(1536, 1024), THUMB_SIDE).unwrap();
        assert!(jpeg.len() < 20_000, "{}", jpeg.len());
        let little = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)
            .unwrap()
            .to_rgb8();
        assert_eq!(little.dimensions(), (320, 213));
        let near = |p: &image::Rgb<u8>, want: [u8; 3]| {
            p.0.iter().zip(want).all(|(a, b)| a.abs_diff(b) < 12)
        };
        assert!(
            near(little.get_pixel(20, 100), [200, 0, 0])
                && near(little.get_pixel(300, 100), [255, 255, 255])
        );
        let tiny = image::load_from_memory_with_format(
            &small(&png(10, 4), THUMB_SIDE).unwrap(),
            image::ImageFormat::Jpeg,
        )
        .unwrap();
        assert_eq!((tiny.width(), tiny.height()), (10, 4), "never enlarged");
        assert!(
            small(&png(4000, 2), THUMB_SIDE).is_some(),
            "a side that would shrink to nothing"
        );
    }
}

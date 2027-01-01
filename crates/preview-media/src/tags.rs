//! What a file calls itself: its title, who it is by, and the picture that goes with it. All of it is optional, and as
//! little to be trusted as the rest of the file: every length is measured by what is there, and nothing is taken that is
//! longer than there is room for. Also said here: whether it is protected, which Windows does not always say.

use safe_read::source::Fault;
use safe_read::worker::Input;

use crate::container::Container;
use crate::system::narrow;

/// The longest tag, and the longest picture in one.
const TAG: u64 = 48 << 20;
const PICTURE: usize = preview_image::cover::BYTES;
const TEXT: usize = 64 << 10;
/// So many boxes, blocks, frames or pages are looked at, and no more.
const STEPS: usize = 20_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    /// As it is stored: a file of its own.
    pub cover: Option<Vec<u8>>,
    pub is_protected: bool,
    /// Whether there is a film in it, of those files that say so where this looks.
    pub has_picture: bool,
    /// Of the tracks of sound, in the order they are in: whether it is the one to be heard.
    pub sounds: Vec<bool>,
}

/// Where the bytes come from.
pub trait Bytes {
    fn size(&self) -> u64;
    fn read_at(&mut self, at: u64, into: &mut [u8]) -> Result<usize, Fault>;

    /// So many from there on, or as many as there are.
    fn some(&mut self, at: u64, length: u64) -> Result<Vec<u8>, Fault> {
        let length = length.min(self.size().saturating_sub(at)).min(TAG);
        let mut bytes = vec![0; length as usize];
        let got = self.read_at(at, &mut bytes)?;
        bytes.truncate(got);
        Ok(bytes)
    }
}

impl Bytes for Input<'_> {
    fn size(&self) -> u64 {
        Input::size(self)
    }

    fn read_at(&mut self, at: u64, into: &mut [u8]) -> Result<usize, Fault> {
        Input::read_at(self, at, into)
    }
}

impl Bytes for &[u8] {
    fn size(&self) -> u64 {
        self.len() as u64
    }

    fn read_at(&mut self, at: u64, into: &mut [u8]) -> Result<usize, Fault> {
        let rest = usize::try_from(at).ok().and_then(|at| self.get(at..));
        let rest = rest.unwrap_or_default();
        let got = rest.len().min(into.len());
        into[..got].copy_from_slice(&rest[..got]);
        Ok(got)
    }
}

pub fn read(file: &mut dyn Bytes, container: Container) -> Result<Tags, Fault> {
    let mut tags = Tags::default();
    match container {
        Container::Mp3 | Container::Adts => {
            id3(file, 0, &mut tags)?;
            last(file, &mut tags)?;
        }
        Container::Flac => {
            let at = id3_length(&file.some(0, 10)?);
            flac(file, at, &mut tags)?;
            if tags == Tags::default() {
                id3(file, 0, &mut tags)?;
            }
        }
        Container::Ogg => ogg(file, &mut tags)?,
        Container::Mp4 => mp4(file, &mut tags)?,
        Container::Asf => asf(file, &mut tags)?,
        Container::Wave => wave(file, &mut tags)?,
        Container::Matroska => matroska(file, &mut tags)?,
        Container::Transport => transport(file, &mut tags)?,
        Container::Avi | Container::Program => {}
    }
    Ok(tags)
}

fn put(to: &mut Option<String>, text: String) {
    let text = text.trim_matches(['\0', ' ']);
    if to.is_none() && !text.is_empty() {
        *to = Some(text.into());
    }
}

pub(crate) fn be(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .take(8)
        .fold(0, |all, byte| all << 8 | u64::from(*byte))
}

pub(crate) fn le(bytes: &[u8]) -> u64 {
    let first = &bytes[..bytes.len().min(8)];
    first
        .iter()
        .rev()
        .fold(0, |all, byte| all << 8 | u64::from(*byte))
}

/// The first `length` of them, and what comes after.
fn split(bytes: &[u8], length: u64) -> Option<(&[u8], &[u8])> {
    bytes.split_at_checked(usize::try_from(length).ok()?)
}

fn wide(bytes: &[u8], big: bool) -> String {
    let units = bytes.as_chunks::<2>().0.iter();
    let units = units.map(|unit| match big {
        true => u16::from_be_bytes(*unit),
        false => u16::from_le_bytes(*unit),
    });
    let all = char::decode_utf16(units.take(TEXT));
    all.map(|c| c.unwrap_or('\u{FFFD}')).collect()
}

/// Whoever wrote it said Latin letters, and often meant those of their own computer.
fn latin(bytes: &[u8]) -> String {
    let bytes = &bytes[..bytes.len().min(TEXT)];
    match std::str::from_utf8(bytes) {
        Ok(text) => text.into(),
        Err(_) => narrow(bytes),
    }
}

// ID3: <https://id3.org/id3v2.4.0-structure>, <https://id3.org/id3v2.3.0>, <https://id3.org/id3v2-00>

/// Seven bits in each byte.
fn seven(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .take(4)
        .fold(0, |all, byte| all << 7 | u64::from(byte & 127))
}

/// How long the tag is that a file begins with, with its own beginning.
pub fn id3_length(head: &[u8]) -> u64 {
    match head {
        [b'I', b'D', b'3', 2..=4, _, flags, rest @ ..] if rest.len() >= 4 => {
            let foot = if flags & 0x10 != 0 { 10 } else { 0 };
            10 + seven(rest) + foot
        }
        _ => 0,
    }
}

fn id3(file: &mut dyn Bytes, at: u64, tags: &mut Tags) -> Result<(), Fault> {
    let head = file.some(at, 10)?;
    let length = id3_length(&head);
    if length > 10 && length <= TAG {
        let all = file.some(at + 10, length - 10)?;
        frames(&all, head[3], head[5], tags);
    }
    Ok(())
}

/// Takes out what was put in so that nothing looks like the beginning of sound.
fn joined(bytes: &[u8]) -> Vec<u8> {
    let mut to = Vec::with_capacity(bytes.len());
    let mut last = 0;
    for byte in bytes {
        if !(last == 0xFF && *byte == 0) {
            to.push(*byte);
        }
        last = *byte;
    }
    to
}

fn frames(all: &[u8], version: u8, flags: u8, tags: &mut Tags) {
    let is_joined = flags & 0x80 != 0;
    let whole = (is_joined && version < 4).then(|| joined(all));
    let mut rest = whole.as_deref().unwrap_or(all);
    if flags & 0x40 != 0 && version > 2 {
        let Some((length, _)) = split(rest, 4) else {
            return;
        };
        // Only the later one counts the length itself.
        let length = match version {
            3 => be(length) + 4,
            _ => seven(length),
        };
        let Some((_, after)) = split(rest, length) else {
            return;
        };
        rest = after;
    }
    let mut is_front = false;
    for _ in 0..STEPS {
        let letters = if version == 2 { 3 } else { 4 };
        let Some((name, after)) = split(rest, letters) else {
            return;
        };
        let Some((length, after)) = split(after, letters) else {
            return;
        };
        let length = match version {
            4 => seven(length),
            _ => be(length),
        };
        let (how, after) = match version {
            2 => (0, after),
            _ => match after {
                [_, how, after @ ..] => (*how, after),
                _ => return,
            },
        };
        let Some((mut body, after)) = split(after, length) else {
            return;
        };
        rest = after;
        // Compressed or encrypted.
        let hidden = if version == 4 { 0x0C } else { 0xC0 };
        if name[0] == 0 || version != 2 && how & hidden != 0 {
            if name[0] == 0 {
                return;
            }
            continue;
        }
        // Before what it says comes which group it is of, and then how long it is.
        let is_of_group = how & if version == 4 { 0x40 } else { 0x20 } != 0;
        let has_length = version == 4 && how & 1 != 0;
        let more = usize::from(is_of_group) + 4 * usize::from(has_length);
        body = body.get(more..).unwrap_or_default();
        let apart = (version == 4 && (how & 2 != 0 || is_joined)).then(|| joined(body));
        let body = apart.as_deref().unwrap_or(body);
        match name {
            b"TIT2" | b"TT2" => put(&mut tags.title, said(body)),
            b"TPE1" | b"TP1" => put(&mut tags.artist, said(body)),
            b"APIC" | b"PIC" => {
                let Some((front, picture)) = attached(body, version == 2) else {
                    continue;
                };
                if picture.len() <= PICTURE && (tags.cover.is_none() || front && !is_front) {
                    is_front = front;
                    tags.cover = Some(picture.to_vec());
                }
            }
            _ => {}
        }
    }
}

/// A text that says how it is written. There may be several, with nothing between them.
fn said(body: &[u8]) -> String {
    let Some((how, text)) = body.split_first() else {
        return String::new();
    };
    let text = match (how, text) {
        (1, [0xFE, 0xFF, text @ ..]) | (2, text) => wide(text, true),
        (1, [0xFF, 0xFE, text @ ..]) | (1, text) => wide(text, false),
        (3, text) => String::from_utf8_lossy(&text[..text.len().min(TEXT)]).into_owned(),
        (_, text) => latin(text),
    };
    let all = text
        .split('\0')
        .map(|one| one.trim_start_matches('\u{FEFF}'));
    let all: Vec<&str> = all.filter(|one| !one.trim().is_empty()).collect();
    all.join(" / ")
}

/// Whether it is the front of it, and the picture.
fn attached(body: &[u8], old: bool) -> Option<(bool, &[u8])> {
    let (how, rest) = body.split_first()?;
    let rest = if old {
        rest.get(3..)?
    } else {
        let end = rest.iter().position(|b| *b == 0)?;
        // What follows would be an address.
        if &rest[..end] == b"-->" {
            return None;
        }
        &rest[end + 1..]
    };
    let (kind, rest) = rest.split_first()?;
    let picture = if matches!(how, 1 | 2) {
        let end = rest.as_chunks::<2>().0.iter().position(|b| *b == [0; 2])?;
        &rest[end * 2 + 2..]
    } else {
        let end = rest.iter().position(|b| *b == 0)?;
        &rest[end + 1..]
    };
    (!picture.is_empty()).then_some((*kind == 3, picture))
}

/// The older tag at the very end.
fn last(file: &mut dyn Bytes, tags: &mut Tags) -> Result<(), Fault> {
    let size = file.size();
    if tags.title.is_some() && tags.artist.is_some() || size < 128 {
        return Ok(());
    }
    let bytes = file.some(size - 128, 128)?;
    if bytes.len() == 128 && bytes.starts_with(b"TAG") {
        let until = |text: &[u8]| latin(text.split(|b| *b == 0).next().unwrap_or_default());
        put(&mut tags.title, until(&bytes[3..33]));
        put(&mut tags.artist, until(&bytes[33..63]));
    }
    Ok(())
}

// FLAC: <https://www.rfc-editor.org/rfc/rfc9639>. Its comments are those of Vorbis: <https://xiph.org/vorbis/doc/v-comment.html>

fn flac(file: &mut dyn Bytes, at: u64, tags: &mut Tags) -> Result<(), Fault> {
    if file.some(at, 4)? != b"fLaC" {
        return Ok(());
    }
    let mut at = at + 4;
    let mut is_front = false;
    for _ in 0..STEPS {
        let head = file.some(at, 4)?;
        let [kind, length @ ..] = &head[..] else {
            break;
        };
        let length = be(length);
        match kind & 127 {
            4 => comments(&file.some(at + 4, length)?, tags),
            6 => {
                let block = file.some(at + 4, length)?;
                if let Some((front, picture)) = pictured(&block) {
                    if tags.cover.is_none() || front && !is_front {
                        is_front = front;
                        tags.cover = Some(picture.to_vec());
                    }
                }
            }
            _ => {}
        }
        at += 4 + length;
        if kind & 128 != 0 || head.len() < 4 {
            break;
        }
    }
    Ok(())
}

fn pictured(block: &[u8]) -> Option<(bool, &[u8])> {
    let (kind, rest) = split(block, 4)?;
    let (mime, rest) = counted(rest, be)?;
    let (_, rest) = counted(rest, be)?;
    let (_, rest) = split(rest, 16)?;
    let (picture, _) = counted(rest, be)?;
    let is_one = mime != b"-->" && (1..=PICTURE).contains(&picture.len());
    is_one.then_some((be(kind) == 3, picture))
}

/// What has its length before it, in four bytes.
fn counted(bytes: &[u8], number: fn(&[u8]) -> u64) -> Option<(&[u8], &[u8])> {
    let (length, rest) = split(bytes, 4)?;
    split(rest, number(length))
}

fn comments(block: &[u8], tags: &mut Tags) {
    let Some((_, rest)) = counted(block, le) else {
        return;
    };
    let Some((count, mut rest)) = split(rest, 4) else {
        return;
    };
    let mut artists: Vec<String> = Vec::new();
    for _ in 0..(le(count) as usize).min(STEPS) {
        let Some((one, after)) = counted(rest, le) else {
            break;
        };
        rest = after;
        let Some(at) = one.iter().position(|b| *b == b'=') else {
            continue;
        };
        let (name, value) = (one[..at].to_ascii_uppercase(), &one[at + 1..]);
        let text = || String::from_utf8_lossy(&value[..value.len().min(TEXT)]).into_owned();
        match &name[..] {
            b"TITLE" => put(&mut tags.title, text()),
            b"ARTIST" if artists.len() < 100 => artists.push(text()),
            b"METADATA_BLOCK_PICTURE" if tags.cover.is_none() => {
                let block = sixty_four(value).unwrap_or_default();
                tags.cover = pictured(&block).map(|(_, picture)| picture.to_vec());
            }
            _ => {}
        }
    }
    put(&mut tags.artist, artists.join(" / "));
}

/// <https://www.rfc-editor.org/rfc/rfc4648>
fn sixty_four(mut text: &[u8]) -> Option<Vec<u8>> {
    const SIX: [u8; 256] = {
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut table = [u8::MAX; 256];
        let mut i = 0;
        while i < alphabet.len() {
            table[alphabet[i] as usize] = i as u8;
            i += 1;
        }
        table
    };
    if text.len() > PICTURE / 3 * 4 + 1_024 {
        return None;
    }
    let mut to = Vec::with_capacity(text.len() / 4 * 3);
    while let Some((four, rest)) = text.split_first_chunk::<4>() {
        let [a, b, c, d] = four.map(|byte| SIX[byte as usize]);
        if a | b | c | d == u8::MAX {
            break;
        }
        to.extend_from_slice(&[a << 2 | b >> 4, b << 4 | c >> 2, c << 6 | d]);
        text = rest;
    }

    // A short group or one with padding or an invalid byte. Only bytes before the first '=' count.
    let (mut bits, mut count) = (0_u32, 0);
    for &byte in text.iter().take_while(|b| **b != b'=') {
        let six = SIX[byte as usize];
        if six == u8::MAX {
            return None;
        }
        bits = bits << 6 | u32::from(six);
        count += 6;
        if count >= 8 {
            count -= 8;
            to.push((bits >> count) as u8);
        }
    }
    Some(to)
}

/// The second packet of the first stream: <https://www.rfc-editor.org/rfc/rfc3533>
fn ogg(file: &mut dyn Bytes, tags: &mut Tags) -> Result<(), Fault> {
    let (mut at, mut stream) = (0, None);
    let (mut packet, mut done) = (Vec::new(), 0);
    for _ in 0..STEPS {
        let head = file.some(at, 27)?;
        if head.len() < 27 || !head.starts_with(b"OggS") {
            return Ok(());
        }
        let laces = file.some(at + 27, head[26].into())?;
        let length: u64 = laces.iter().map(|n| u64::from(*n)).sum();
        let from = at + 27 + laces.len() as u64;
        at = from + length;
        if *stream.get_or_insert(le(&head[14..18])) != le(&head[14..18]) {
            continue;
        }
        let body = file.some(from, length)?;
        let mut rest = &body[..];
        for lace in laces {
            let Some((piece, after)) = split(rest, lace.into()) else {
                return Ok(());
            };
            rest = after;
            if done == 1 {
                packet.extend(piece);
            }
            if lace < 255 {
                done += 1;
            }
            if done == 2 {
                let after = |name: &[u8], more: usize| {
                    packet.strip_prefix(name).and_then(|rest| rest.get(more..))
                };
                // The last is FLAC, whose block says how long it is as well.
                let block = after(b"\x03vorbis", 0)
                    .or_else(|| after(b"OpusTags", 0))
                    .or_else(|| after(b"\x04", 3))
                    .or_else(|| after(b"\x84", 3));
                if let Some(block) = block {
                    comments(block, tags);
                }
                return Ok(());
            }
        }
        if packet.len() as u64 > TAG {
            return Ok(());
        }
    }
    Ok(())
}

// MP4: <https://developer.apple.com/documentation/quicktime-file-format>

/// What a box is called, where its content begins, and where that ends.
type Box4 = ([u8; 4], u64, u64);

fn next_box(file: &mut dyn Bytes, at: u64, end: u64) -> Result<Option<Box4>, Fault> {
    if at.saturating_add(8) > end {
        return Ok(None);
    }
    let head = file.some(at, 16)?;
    let Some((name, short)) = head.get(4..8).zip(head.get(..4)) else {
        return Ok(None);
    };
    let name = [name[0], name[1], name[2], name[3]];
    let (length, from) = match be(short) {
        0 => (end - at, 8),
        1 => match head.get(8..16) {
            Some(long) => (be(long), 16),
            None => return Ok(None),
        },
        length => (length, 8),
    };
    let next = at.saturating_add(length);
    // One that goes on after the end of the file has all there is.
    Ok((length >= from).then(|| (name, at + from, next.min(end))))
}

fn mp4(file: &mut dyn Bytes, tags: &mut Tags) -> Result<(), Fault> {
    let mut steps = 0;
    let end = file.size();
    boxes(file, (0, end), &mut Vec::new(), &mut steps, tags)
}

fn boxes(
    file: &mut dyn Bytes,
    (mut at, end): (u64, u64),
    path: &mut Vec<[u8; 4]>,
    steps: &mut usize,
    tags: &mut Tags,
) -> Result<(), Fault> {
    while let Some((name, from, to)) = next_box(file, at, end)? {
        *steps += 1;
        if *steps > STEPS {
            return Ok(());
        }
        at = to;
        let within = path.last().copied();
        let inner = match (&name, within.as_ref()) {
            (b"moov", None)
            | (b"trak" | b"udta" | b"meta", Some(b"moov"))
            | (b"mdia", Some(b"trak"))
            | (b"minf", Some(b"mdia"))
            | (b"stbl", Some(b"minf"))
            | (b"ilst", Some(b"meta"))
            | (b"\xA9nam" | b"\xA9ART" | b"covr", Some(b"ilst")) => Some(from),
            // Four bytes come first, but not in every file.
            (b"meta", Some(b"udta")) => {
                let is_plain = file.some(from + 4, 4)? == b"hdlr";
                Some(if is_plain { from } else { from + 4 })
            }
            (b"stsd", Some(b"stbl")) => {
                let kind = file.some(from + 12, 4)?;
                let hidden = [b"encv", b"enca", b"drms", b"drmi", b"drmt"];
                tags.is_protected |= hidden.iter().any(|h| kind == **h);
                None
            }
            (b"tkhd", Some(b"trak")) => {
                // Whether it is on by itself: taken back if it is no sound.
                let flags = be(&file.some(from + 1, 3)?);
                tags.sounds.push(flags & 1 != 0);
                None
            }
            (b"hdlr", Some(b"mdia")) => {
                let kind = file.some(from + 8, 4)?;
                tags.has_picture |= kind == b"vide";
                if kind != b"soun" {
                    tags.sounds.pop();
                }
                None
            }
            (b"data", Some(b"\xA9nam" | b"\xA9ART")) => {
                let text = file.some(from + 8, (to - from).saturating_sub(8).min(TEXT as u64))?;
                let text = String::from_utf8_lossy(&text).into_owned();
                let is_title = within == Some(*b"\xA9nam");
                put(
                    if is_title {
                        &mut tags.title
                    } else {
                        &mut tags.artist
                    },
                    text,
                );
                None
            }
            (b"data", Some(b"covr")) => {
                let length = (to - from).saturating_sub(8);
                if tags.cover.is_none() && (1..=PICTURE as u64).contains(&length) {
                    tags.cover = Some(file.some(from + 8, length)?);
                }
                None
            }
            _ => None,
        };
        if let Some(from) = inner {
            path.push(name);
            boxes(file, (from, to), path, steps, tags)?;
            path.pop();
        }
    }
    Ok(())
}

// ASF: <https://learn.microsoft.com/en-us/windows/win32/wmformat/overview-of-the-asf-format>

const DESCRIBED: [u8; 16] = *b"\x33\x26\xB2\x75\x8E\x66\xCF\x11\xA6\xD9\x00\xAA\x00\x62\xCE\x6C";
const DESCRIBED_MORE: [u8; 16] =
    *b"\x40\xA4\xD0\xD2\x07\xE3\xD2\x11\x97\xF0\x00\xA0\xC9\x5E\xA8\x50";
const ENCRYPTED: [u8; 16] = *b"\xFB\xB3\x11\x22\x23\xBD\xD2\x11\xB4\xB7\x00\xA0\xC9\x55\xFC\x6E";
const ENCRYPTED_MORE: [u8; 16] =
    *b"\x14\xE6\x8A\x29\x22\x26\x17\x4C\xB9\x35\xDA\xE0\x7E\xE9\x28\x9C";
const HEADER_MORE: [u8; 16] = *b"\xB5\x03\xBF\x5F\x2E\xA9\xCF\x11\x8E\xE3\x00\xC0\x0C\x20\x53\x65";
const STREAM: [u8; 16] = *b"\x91\x07\xDC\xB7\xB7\xA9\xCF\x11\x8E\xE6\x00\xC0\x0C\x20\x53\x65";
const SOUND: [u8; 16] = *b"\x40\x9E\x69\xF8\x4D\x5B\xCF\x11\xA8\xFD\x00\x80\x5F\x5C\x44\x2B";
const LIBRARY: [u8; 16] = *b"\x94\x1C\x23\x44\x98\x94\xD1\x49\xA1\x41\x1D\x13\x4E\x45\x70\x54";

fn asf(file: &mut dyn Bytes, tags: &mut Tags) -> Result<(), Fault> {
    let length = file.some(16, 8)?;
    let all = file.some(30, le(&length).saturating_sub(30))?;
    objects(&all, tags, true);
    Ok(())
}

fn objects(mut rest: &[u8], tags: &mut Tags, is_outer: bool) {
    for _ in 0..STEPS {
        let Some((head, _)) = split(rest, 24) else {
            return;
        };
        let length = le(&head[16..]);
        let Some((whole, after)) = split(rest, length).filter(|_| length >= 24) else {
            return;
        };
        rest = after;
        let body = &whole[24..];
        let id: &[u8; 16] = head.first_chunk().expect("there are 24");
        match *id {
            DESCRIBED => described(body, tags),
            DESCRIBED_MORE => named(body, tags, false),
            LIBRARY => named(body, tags, true),
            ENCRYPTED | ENCRYPTED_MORE => tags.is_protected = true,
            STREAM if body.starts_with(&SOUND) => tags.sounds.push(false),
            // Whatever else there is in it.
            STREAM => tags.has_picture = true,
            HEADER_MORE if is_outer => objects(body.get(22..).unwrap_or_default(), tags, false),
            _ => {}
        }
    }
}

fn described(body: &[u8], tags: &mut Tags) {
    let Some((lengths, rest)) = split(body, 10) else {
        return;
    };
    let Some((title, rest)) = split(rest, le(&lengths[..2])) else {
        return;
    };
    put(&mut tags.title, wide(title, false));
    if let Some((artist, _)) = split(rest, le(&lengths[2..4])) {
        put(&mut tags.artist, wide(artist, false));
    }
}

/// Values with a name each. In the `library` each also says which stream it is for.
fn named(body: &[u8], tags: &mut Tags, library: bool) {
    let Some((count, mut rest)) = split(body, 2) else {
        return;
    };
    for _ in 0..le(count) {
        let one = if library {
            split(rest, 12).and_then(|(head, rest)| {
                let (name, rest) = split(rest, le(&head[4..6]))?;
                let (value, rest) = split(rest, le(&head[8..12]))?;
                Some((name, value, rest))
            })
        } else {
            split(rest, 2).and_then(|(length, rest)| {
                let (name, rest) = split(rest, le(length))?;
                let (head, rest) = split(rest, 4)?;
                let (value, rest) = split(rest, le(&head[2..4]))?;
                Some((name, value, rest))
            })
        };
        let Some((name, value, after)) = one else {
            return;
        };
        rest = after;
        if wide(name, false).trim_end_matches('\0') == "WM/Picture" && tags.cover.is_none() {
            tags.cover = drawn(value).map(<[u8]>::to_vec);
        }
    }
}

/// Its kind, its length, what it is and what is said of it, and then the picture.
fn drawn(value: &[u8]) -> Option<&[u8]> {
    let (head, mut rest) = split(value, 5)?;
    for _ in 0..2 {
        let end = rest.as_chunks::<2>().0.iter().position(|b| *b == [0; 2])?;
        rest = &rest[end * 2 + 2..];
    }
    let (picture, _) = split(rest, le(&head[1..5]))?;
    (1..=PICTURE).contains(&picture.len()).then_some(picture)
}

// WAV: <https://learn.microsoft.com/en-us/windows/win32/xaudio2/resource-interchange-file-format--riff->

fn wave(file: &mut dyn Bytes, tags: &mut Tags) -> Result<(), Fault> {
    let mut at = 12;
    for _ in 0..STEPS {
        let head = file.some(at, 12)?;
        let Some((name, rest)) = split(&head, 4) else {
            break;
        };
        let length = le(&rest[..rest.len().min(4)]);
        match name {
            b"LIST" if head.ends_with(b"INFO") => {
                let all = file.some(at + 12, length.saturating_sub(4))?;
                let mut rest = &all[..];
                while let Some((name, after)) = split(rest, 4) {
                    let Some((text, after)) = counted(after, le) else {
                        break;
                    };
                    match name {
                        b"INAM" => put(&mut tags.title, latin(text)),
                        b"IART" => put(&mut tags.artist, latin(text)),
                        _ => {}
                    }
                    rest = after.get(text.len() % 2..).unwrap_or_default();
                }
            }
            b"id3 " | b"ID3 " => id3(file, at + 8, tags)?,
            _ => {}
        }
        at += 8 + length + length % 2;
        if at >= file.size() {
            break;
        }
    }
    Ok(())
}

// Matroska: <https://www.rfc-editor.org/rfc/rfc9559>

/// The number of an element, or a length, and how many bytes it takes. None for a length nobody knew.
fn number(bytes: &[u8], is_length: bool) -> Option<(Option<u64>, usize)> {
    let first = *bytes.first()?;
    let count = first.leading_zeros() as usize + 1;
    let all = be(bytes.get(..count).filter(|_| count <= 8)?);
    if !is_length {
        return Some((Some(all), count));
    }
    let most = (1_u64 << (7 * count)) - 1;
    let value = all & most;
    Some(((value != most).then_some(value), count))
}

fn matroska(file: &mut dyn Bytes, tags: &mut Tags) -> Result<(), Fault> {
    let (mut at, mut end) = (0, file.size());
    for _ in 0..STEPS {
        let head = file.some(at, 12)?;
        let Some((id, length, from)) = element(&head) else {
            break;
        };
        let from = at + from as u64;
        match id {
            0x1853_8067 => {
                end = end.min(from.saturating_add(length.unwrap_or(u64::MAX)));
                at = from;
                continue;
            }
            // The sound and the pictures: what is told of them is before.
            0x1F43_B675 => break,
            0x1549_A966 => {
                let all = file.some(from, length.unwrap_or(0).min(1 << 20))?;
                elements(&all, &mut |id, body| {
                    if id == 0x7BA9 {
                        let some = &body[..body.len().min(TEXT)];
                        put(&mut tags.title, String::from_utf8_lossy(some).into());
                    }
                });
            }
            0x1654_AE6B => {
                let all = file.some(from, length.unwrap_or(0).min(4 << 20))?;
                elements(&all, &mut |id, track| {
                    if id == 0xAE {
                        self::track(track, tags);
                    }
                });
                break;
            }
            _ => {}
        }
        let Some(length) = length else {
            break;
        };
        at = from.saturating_add(length);
        if at >= end {
            break;
        }
    }
    Ok(())
}

fn element(bytes: &[u8]) -> Option<(u64, Option<u64>, usize)> {
    let (id, first) = number(bytes, false)?;
    let (length, second) = number(bytes.get(first..)?, true)?;
    Some((id?, length, first + second))
}

fn elements(mut rest: &[u8], each: &mut dyn FnMut(u64, &[u8])) {
    while let Some((id, length, from)) = element(rest) {
        let Some((body, after)) = length.and_then(|length| split(&rest[from..], length)) else {
            return;
        };
        each(id, body);
        rest = after;
    }
}

fn track(track: &[u8], tags: &mut Tags) {
    let (mut is_film, mut is_sound, mut is_default, mut is_on) = (false, false, true, true);
    elements(track, &mut |id, body| match id {
        0x83 => (is_film, is_sound) = (be(body) == 1, be(body) == 2),
        0x88 => is_default = be(body) != 0,
        0xB9 => is_on = be(body) != 0,
        0x6D80 => elements(body, &mut |_, encoding| {
            elements(encoding, &mut |id, _| tags.is_protected |= id == 0x5035);
        }),
        _ => {}
    });
    tags.has_picture |= is_film;
    if is_sound {
        tags.sounds.push(is_default && is_on);
    }
}

// TS: <https://www.itu.int/rec/T-REC-H.222.0>

/// So much of the beginning is looked at for the list of what is in it.
const LIST: u64 = 1 << 20;

fn transport(file: &mut dyn Bytes, tags: &mut Tags) -> Result<(), Fault> {
    let all = file.some(0, LIST)?;
    let starts = [188, 192].into_iter().find_map(|length| {
        let is_one = |start: &usize| {
            let mut at = all[*start..].iter().step_by(length).take(4);
            at.len() == 4 && at.all(|byte| *byte == 0x47)
        };
        Some(((0..length.min(all.len())).find(is_one)?, length))
    });
    let Some((start, length)) = starts else {
        return Ok(());
    };
    let mut list = None;
    for packet in all[start..].chunks(length).filter(|p| p.len() >= 188) {
        let packet = &packet[..188];
        let id = u16::from_be_bytes([packet[1] & 0x1F, packet[2]]);
        let is_first = packet[1] & 0x40 != 0;
        let skip = match packet[3] >> 4 & 3 {
            1 => 4,
            3 => 5 + usize::from(packet[4]),
            _ => continue,
        };
        // A table begins after as many bytes as it says. One that goes on in the next packet is cut short here.
        let table = packet.get(skip..).filter(|_| is_first);
        let table = table.and_then(|t| t.get(1 + usize::from(*t.first()?)..));
        let Some(table) = table else {
            continue;
        };
        let end = 3 + (be(table.get(1..3).unwrap_or_default()) & 0xFFF) as usize;
        let table = &table[..end.saturating_sub(4).min(table.len())];
        if id == 0 && list.is_none() {
            let programs = table.get(8..).unwrap_or_default().as_chunks::<4>().0;
            let first = programs.iter().find(|p| p[..2] != [0, 0]);
            list = first.map(|p| u16::from_be_bytes([p[2] & 0x1F, p[3]]));
        } else if list == Some(id) && table.first() == Some(&2) {
            let skip = be(table.get(10..12).unwrap_or_default()) & 0xFFF;
            let mut rest = table.get(12 + skip as usize..).unwrap_or_default();
            while let Some((one, after)) = split(rest, 5) {
                let (_, more) = split(after, be(&one[3..5]) & 0xFFF).unwrap_or((after, &[]));
                let said = &after[..after.len() - more.len()];
                match one[0] {
                    1 | 2 | 0x10 | 0x1B | 0x24 | 0xEA => tags.has_picture = true,
                    3 | 4 | 0x0F | 0x11 | 0x80..=0x87 | 0xA1 | 0xA2 => tags.sounds.push(false),
                    // In Europe what it is comes after it: AC-3, its successor, or DTS.
                    6 if is_sound(said) => tags.sounds.push(false),
                    _ => {}
                }
                rest = more;
            }
            return Ok(());
        }
    }
    Ok(())
}

/// Whether one of these says so. There may be others before it, such as the language.
fn is_sound(mut said: &[u8]) -> bool {
    while let [kind, length, after @ ..] = said {
        let Some(after) = after.get(usize::from(*length)..) else {
            return false;
        };
        if matches!(kind, 0x6A | 0x7A | 0x7B) {
            return true;
        }
        said = after;
    }
    false
}

#[cfg(test)]
mod tests;

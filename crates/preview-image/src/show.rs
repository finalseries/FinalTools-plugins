//! The decoder of pictures, in the process that reads.

use std::io::ErrorKind;

use safe_read::kind::{by_head, Format};
use safe_read::worker::{Decoder, Extent, Input, Out, Problem};

use crate::color::{Described, Dots, Paint, Space};
use crate::file::File;
use crate::film::{self, Of};
use crate::marks::{self, Marks};
use crate::part::{bytes_of, Sheet};
use crate::plan::{self, Costs, Fit};
use crate::send::Send;
use crate::turn::{noted, Turn};
use crate::wic;

/// Shows all formats of pictures there are here. Of one that moves it shows the first picture, and then the others as they are
/// asked for.
pub struct Pictures;

impl Decoder for Pictures {
    fn formats(&self) -> &'static [Format] {
        &[
            Format::Jpeg,
            Format::Png,
            Format::Gif,
            Format::WebP,
            Format::Bmp,
            Format::Tiff,
            Format::Ico,
            Format::Heic,
            Format::Avif,
        ]
    }

    fn has_support(&self, format: Format) -> bool {
        wic::decodes(format)
    }

    fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
        // Whatever else the extension says, this is not.
        let format = format_of(input.head()).ok_or(Problem::Damaged)?;
        decode(input, format, out, &Fit::ALL)?;
        Ok(Extent::Whole)
    }
}

/// By what is in it alone.
pub fn format_of(head: &[u8]) -> Option<Format> {
    let is_icon = head.starts_with(&[0, 0, 1, 0]);
    by_head(head, None).or(is_icon.then_some(Format::Ico))
}

/// Hands over the picture of a file of that format.
pub fn decode(input: &mut Input, format: Format, out: &mut Out, fit: &Fit) -> Result<(), Problem> {
    let marks = match format {
        Format::Gif => return gif(input, out, fit),
        Format::WebP => return webp(input, out, fit),
        Format::Png => {
            let marks = marks::png(input)?;
            return png(input, marks, out, fit);
        }
        Format::Jpeg => marks::jpeg(input)?,
        Format::Tiff => marks::tiff(input)?,
        Format::Heic => marks::heif(input, HEIC)?,
        Format::Avif => marks::heif(input, AVIF)?,
        _ => Marks::none(),
    };
    wic::show(input, format, marks, out, fit)
}

/// How large the pictures of one that moves are, if they are not too large to do so. The first one is as large as the others.
fn moving(
    held: (u32, u32),
    size: (u32, u32),
    bytes: u64,
    each: f64,
) -> Result<Option<(u32, u32)>, Problem> {
    if u64::from(size.0) * u64::from(size.1) > plan::MOVING {
        return Ok(None);
    }
    let other = plan::moving(size, bytes, film::costs(each)).map_err(Problem::Over)?;
    Ok(Some((held.0.min(other.0), held.1.min(other.1))))
}

// As measured.
const HEIC: Costs = Costs {
    base: 62 << 20,
    each: 4.7,
};
const AVIF: Costs = Costs {
    base: 14 << 20,
    each: 5.3,
};

/// <https://www.w3.org/Graphics/GIF/spec-gif89a.txt>
fn gif(input: &mut Input, out: &mut Out, fit: &Fit) -> Result<(), Problem> {
    let bytes = input.size();
    let (file, failed) = File::new(input);
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::Indexed);
    options.set_memory_limit(gif::MemoryLimit::Bytes((64 << 20).try_into().unwrap()));
    let mut decoder = options.read_info(file).map_err(|_| failed.why())?;
    let mut size = (u32::from(decoder.width()), u32::from(decoder.height()));
    let frame = decoder.next_frame_info().map_err(|_| failed.why())?;
    let frame = frame.ok_or(Problem::Damaged)?;
    let (left, top) = (usize::from(frame.left), usize::from(frame.top));
    let (w, h) = (usize::from(frame.width), usize::from(frame.height));
    let (clear, interlaced) = (frame.transparent, frame.interlaced);
    if w == 0 || h == 0 {
        return Err(Problem::Damaged);
    }
    if size.0 == 0 || size.1 == 0 {
        size = (w as u32, h as u32);
    }
    let costs = Costs {
        base: 14 << 20,
        // A byte for each dot of what may be smaller than the whole.
        each: (w * h) as f64 / (f64::from(size.0) * f64::from(size.1)),
    };
    let mut held = plan::held(size, bytes, costs, 4, fit, Turn::NONE).map_err(Problem::Over)?;
    let list = decoder.palette().map_err(|_| Problem::Damaged)?;
    let mut colours = [[0, 0, 0, 255_u8]; 256];
    for (to, [r, g, b]) in colours.iter_mut().zip(list.as_chunks::<3>().0) {
        *to = [*b, *g, *r, 255];
    }
    if let Some(clear) = clear {
        colours[usize::from(clear)] = [0; 4];
    }
    // The rows as they come, and where each goes.
    let order: Vec<usize> = if interlaced {
        let passes = [(0, 8), (4, 8), (2, 4), (1, 2)];
        let rows = passes.iter().flat_map(|(from, by)| (*from..h).step_by(*by));
        rows.collect()
    } else {
        (0..h).collect()
    };
    let mut dots = vec![0_u8; w * h];
    let mut there = vec![false; h];
    let mut is_all = true;
    for y in order {
        let row = &mut dots[y * w..][..w];
        match decoder.fill_buffer(row) {
            Ok(true) => there[y] = true,
            // Only a part of the row, or none.
            Ok(false) | Err(_) => {
                is_all = false;
                break;
            }
        }
    }
    if let Problem::Reading(fault) = failed.why() {
        return Err(fault.into());
    }
    if !there.contains(&true) {
        return Err(Problem::Damaged);
    }
    // What comes next may be another picture or the end, or neither.
    let (moves, ends) = match is_all.then(|| decoder.next_frame_info()) {
        Some(Ok(next)) => (next.is_some(), true),
        Some(Err(_)) => (false, false),
        None => (false, true),
    };
    let mut plays = false;
    if moves && fit.plays {
        // Each of them may be as large as the whole.
        if let Some(other) = moving(held, size, bytes, 1.0)? {
            (held, plays) = (other, true);
        }
    }
    let profile = decoder.icc_profile().map(<[u8]>::to_vec);
    let described = profile.map_or(Described::Nothing, Described::Icc);
    let mut one = Vec::new();
    let paint = Paint::new(Dots::Rgba, &described);
    for colour in &mut colours {
        colour.swap(0, 2);
        paint.row(&colour[..], &mut one);
        colour.copy_from_slice(&one);
    }
    let sheet = Sheet {
        size,
        held,
        turn: Turn::NONE,
        format: Format::Gif,
        count: 1,
        which: 1,
        moves,
    };
    let paint = Paint::new(Dots::Bgra, &Described::Nothing);
    let mut send = Send::new(out, sheet, paint, size);
    let width = size.0 as usize;
    let last = there.iter().rposition(|t| *t).unwrap_or(0);
    let mut row = vec![0_u8; width * 4];
    for y in 0..size.1 as usize {
        if !is_all && y > top + last {
            break;
        }
        row.fill(0);
        let inside = y.checked_sub(top).filter(|y| *y < h && there[*y]);
        if let Some(y) = inside {
            let to = row.as_chunks_mut::<4>().0.iter_mut().skip(left);
            for (to, dot) in to.zip(&dots[y * w..][..w]) {
                *to = colours[usize::from(*dot)];
            }
        }
        send.row(&row);
    }
    let any = send.end();
    if let Problem::Reading(fault) = failed.why() {
        return Err(fault.into());
    }
    drop(decoder);
    if !(any && is_all && ends) {
        return Err(Problem::Damaged);
    }
    if plays {
        film::play(input, out, sheet, Of::Gif, false)?;
    }
    Ok(())
}

/// The rows of a PNG as they are seen, whatever it has them as.
pub struct Rows {
    /// How many numbers there are of a dot, and how many bytes in each.
    parts: usize,
    each: usize,
    pub dots: Dots,
    row: Vec<u8>,
    wide: Vec<u8>,
}

impl Rows {
    pub fn new<R: std::io::BufRead + std::io::Seek>(
        reader: &png::Reader<R>,
        described: &Described,
    ) -> Rows {
        let (colour, depth) = reader.output_color_type();
        let deep = depth == png::BitDepth::Sixteen;
        // A profile for gray is for nothing else, and one for colours not for gray.
        let profile = described.profile();
        let is_gray = profile.is_none_or(|p| p.space() == Some(Space::Gray));
        let (parts, dots) = match (colour, deep) {
            (png::ColorType::Grayscale, false) if is_gray => (1, Dots::Gray),
            (png::ColorType::Grayscale, true) if is_gray => (1, Dots::Gray16),
            (png::ColorType::Grayscale, false) => (1, Dots::Rgb),
            (png::ColorType::Grayscale, true) => (1, Dots::Rgb16),
            (png::ColorType::GrayscaleAlpha, false) if is_gray => (2, Dots::GrayClear),
            (png::ColorType::GrayscaleAlpha, true) if is_gray => (2, Dots::GrayClear16),
            (png::ColorType::GrayscaleAlpha, false) => (2, Dots::Rgba),
            (png::ColorType::GrayscaleAlpha, true) => (2, Dots::Rgba16),
            (png::ColorType::Rgba, false) => (4, Dots::Rgba),
            (png::ColorType::Rgba, true) => (4, Dots::Rgba16),
            (_, false) => (3, Dots::Rgb),
            (_, true) => (3, Dots::Rgb16),
        };
        Rows {
            parts,
            each: if deep { 2 } else { 1 },
            dots,
            row: Vec::new(),
            wide: Vec::new(),
        }
    }

    pub fn is_clear(&self) -> bool {
        self.dots.is_clear()
    }

    /// As a [`Paint`] takes it.
    pub fn plain(&mut self, from: &[u8]) -> &[u8] {
        let (row, wide, each) = (&mut self.row, &mut self.wide, self.each);
        row.clear();
        row.extend_from_slice(from);
        if each == 2 {
            // The upper half is first in the file.
            row.as_chunks_mut::<2>().0.iter_mut().for_each(|n| {
                *n = u16::from_be_bytes(*n).to_ne_bytes();
            });
        }
        if self.parts * each != self.dots.bytes() {
            // Gray, as three colours that are the same.
            wide.clear();
            for gray in row.chunks_exact(self.parts * each) {
                wide.extend_from_slice(&gray[..each]);
                wide.extend_from_slice(&gray[..each]);
                wide.extend_from_slice(gray);
            }
            std::mem::swap(row, wide);
        }
        row
    }
}

/// <https://www.w3.org/TR/png-3/>
pub fn png(input: &mut Input, marks: Marks, out: &mut Out, fit: &Fit) -> Result<(), Problem> {
    let bytes = input.size();
    let mut plays = None;
    if marks.moves && fit.plays {
        plays = moving(marks.size, marks.size, bytes, marks.dot as f64)?;
    }
    let sheet = |held: (u32, u32)| Sheet {
        size: marks.size,
        held: plays.map_or(held, |p| (p.0.min(held.0), p.1.min(held.1))),
        turn: marks.turn,
        format: Format::Png,
        count: 1,
        which: 1,
        moves: marks.moves,
    };
    if marks.waits {
        if let Some(held) = plays {
            // There is room for all of one, so that it is no different from the others.
            let of = Of::Png(&marks.described);
            let shown = film::play(input, out, sheet(held), of, true);
            if out.has_begun() || shown != Err(Problem::Damaged) {
                return shown;
            }
        }
        // It takes Windows a part of the memory.
        return wic::show(input, Format::Png, marks, out, fit);
    }
    let (file, failed) = File::new(input);
    let limits = png::Limits { bytes: 64 << 20 };
    let mut decoder = png::Decoder::new_with_limits(file, limits);
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(|_| failed.why())?;
    let size = marks.size;
    let mut rows = Rows::new(&reader, &marks.described);
    let each = bytes_of(rows.is_clear());
    let held = plan::held(size, bytes, marks.costs, each, fit, marks.turn);
    let sheet = sheet(held.map_err(Problem::Over)?);
    let paint = Paint::new(rows.dots, &marks.described);
    let mut send = Send::new(out, sheet, paint, size);
    let mut count = 0;
    while let Ok(Some(next)) = reader.next_row() {
        send.row(rows.plain(next.data()));
        count += 1;
    }
    let any = send.end();
    if let Problem::Reading(fault) = failed.why() {
        return Err(fault.into());
    }
    drop(reader);
    // One that moves may be whole up to where it is not.
    if !(any && count == size.1 && (plays.is_some() || marks.moves && !fit.plays || !marks.is_cut))
    {
        return Err(Problem::Damaged);
    }
    match plays {
        Some(_) => film::play(input, out, sheet, Of::Png(&marks.described), false),
        None => Ok(()),
    }
}

/// <https://www.rfc-editor.org/rfc/rfc9649>
fn webp(input: &mut Input, out: &mut Out, fit: &Fit) -> Result<(), Problem> {
    let bytes = input.size();
    let (file, failed) = File::new(input);
    let wrong = |error: image_webp::DecodingError| match (error, failed.why()) {
        (_, Problem::Reading(fault)) => Problem::Reading(fault),
        (image_webp::DecodingError::IoError(e), _) if e.kind() == ErrorKind::OutOfMemory => {
            Problem::TooMuchMemory(256 << 20)
        }
        _ => Problem::Damaged,
    };
    let mut decoder = image_webp::WebPDecoder::new(file).map_err(wrong)?;
    let size = decoder.dimensions();
    let dots = if decoder.has_alpha() {
        Dots::Rgba
    } else {
        Dots::Rgb
    };
    let moves = decoder.is_animated() && decoder.num_frames() > 1;
    let part = dots.bytes() as f64;
    let is_lossy = decoder.is_lossy();
    // At first what decoding takes, and then all dots at once with those that are handed over.
    let decoding = if is_lossy { 1.7 + part } else { 4.4 + part };
    let most = |each| Costs {
        base: 14 << 20,
        each,
    };
    let turn = match decoder.exif_metadata() {
        Ok(Some(notes)) => noted(&notes),
        _ => Turn::NONE,
    };
    let held = |each| plan::held(size, bytes, most(each), dots.bytes(), fit, turn);
    let (held, least) = (held(part).map_err(Problem::Over)?, held(decoding));
    if let Err(limit) = least {
        return Err(Problem::Over(limit));
    }
    let mut held = held;
    let mut plays = false;
    if moves && fit.plays {
        let each = decoding * film::at_once(size) as f64;
        // Nothing comes back in these.
        if let Some(other) = moving(held, size, bytes, each - 4.0)? {
            (held, plays) = (other, true);
        }
    }
    let described = match decoder.icc_profile() {
        Ok(Some(profile)) => Described::Icc(profile),
        _ => Described::Nothing,
    };
    let length = decoder.output_buffer_size().ok_or(Problem::Damaged)?;
    let mut all = vec![0; length];
    if decoder.is_animated() {
        decoder.read_frame(&mut all).map_err(wrong)?;
    } else {
        decoder.read_image(&mut all).map_err(wrong)?;
    }
    drop(decoder);
    let sheet = Sheet {
        size,
        held,
        turn,
        format: Format::WebP,
        count: 1,
        which: 1,
        moves,
    };
    let mut send = Send::new(out, sheet, Paint::new(dots, &described), size);
    let row = size.0 as usize * bytes_of(dots.is_clear());
    all.chunks_exact(row).for_each(|row| send.row(row));
    send.end();
    drop(all);
    if plays {
        film::play(input, out, sheet, Of::WebP(&described), false)?;
    }
    Ok(())
}

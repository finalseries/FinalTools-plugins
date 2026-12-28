//! Pictures of all formats, made here.

use std::io::Cursor;

/// Red, green, blue and how much is seen of it, from the upper left corner on.
#[derive(Clone)]
pub struct Dots {
    pub size: (u32, u32),
    pub dots: Vec<[u8; 4]>,
}

pub const RED: [u8; 4] = [220, 30, 40, 255];
pub const GREEN: [u8; 4] = [20, 160, 60, 255];
pub const BLUE: [u8; 4] = [30, 60, 200, 255];
pub const YELLOW: [u8; 4] = [240, 210, 40, 255];

/// As it is asked for in the window: blue first.
pub fn seen([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    [b, g, r, a]
}

impl Dots {
    pub fn new(size: (u32, u32), how: impl Fn(u32, u32) -> [u8; 4]) -> Dots {
        let (w, h) = size;
        let dots = (0..h).flat_map(|y| (0..w).map(move |x| (x, y)));
        let dots = dots.map(|(x, y)| how(x, y)).collect();
        Dots { size, dots }
    }

    /// Four colours, one in each corner: however it is turned, that is seen.
    pub fn corners(size: (u32, u32)) -> Dots {
        let (w, h) = size;
        Dots::new(size, |x, y| match (x < w / 2, y < h / 2) {
            (true, true) => RED,
            (false, true) => GREEN,
            (true, false) => BLUE,
            (false, false) => YELLOW,
        })
    }

    pub fn at(&self, x: u32, y: u32) -> [u8; 4] {
        self.dots[(y * self.size.0 + x) as usize]
    }

    /// As it has to be stored so that it is seen like this with that note.
    pub fn stored(&self, turn: u32) -> Dots {
        let (w, h) = self.size;
        let size = if (5..=8).contains(&turn) {
            (h, w)
        } else {
            (w, h)
        };
        let (r, b) = (w - 1, h - 1);
        // Where on what is seen the dot of a row and a column is, as the list of the eight has it.
        Dots::new(size, |x, y| match turn {
            2 => self.at(r - x, y),
            3 => self.at(r - x, b - y),
            4 => self.at(x, b - y),
            5 => self.at(y, x),
            6 => self.at(r - y, x),
            7 => self.at(r - y, b - x),
            8 => self.at(y, b - x),
            _ => self.at(x, y),
        })
    }

    pub fn rgb(&self) -> Vec<u8> {
        self.dots.iter().flat_map(|d| [d[0], d[1], d[2]]).collect()
    }

    pub fn rgba(&self) -> Vec<u8> {
        self.dots.as_flattened().to_vec()
    }
}

/// What a camera notes: which way up it is, and nothing else.
pub fn notes(turn: u16) -> Vec<u8> {
    let mut notes = b"II\x2A\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    notes.extend(turn.to_le_bytes());
    notes.extend([0; 6]);
    notes
}

pub fn jpeg(dots: &Dots, notes: Option<&[u8]>) -> Vec<u8> {
    jpeg_so(dots, notes, None, false)
}

pub fn jpeg_so(dots: &Dots, notes: Option<&[u8]>, icc: Option<&[u8]>, waits: bool) -> Vec<u8> {
    let mut to = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut to, 95);
    encoder.set_progressive(waits);
    if let Some(notes) = notes {
        let notes = [b"Exif\0\0", notes].concat();
        encoder.add_app_segment(1, notes).unwrap();
    }
    if let Some(icc) = icc {
        encoder.add_icc_profile(icc).unwrap();
    }
    let (w, h) = (dots.size.0 as u16, dots.size.1 as u16);
    encoder
        .encode(&dots.rgb(), w, h, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    to
}

#[derive(Clone, Copy, Default)]
pub struct Png<'a> {
    pub clear: bool,
    pub notes: Option<&'a [u8]>,
    pub icc: Option<&'a [u8]>,
    pub frames: u32,
}

pub fn png(dots: &Dots, how: Png) -> Vec<u8> {
    let mut to = Vec::new();
    let (w, h) = dots.size;
    let mut info = png::Info::with_size(w, h);
    info.color_type = if how.clear {
        png::ColorType::Rgba
    } else {
        png::ColorType::Rgb
    };
    info.bit_depth = png::BitDepth::Eight;
    info.icc_profile = how.icc.map(Into::into);
    info.exif_metadata = how.notes.map(Into::into);
    let mut encoder = png::Encoder::with_info(&mut to, info).unwrap();
    if how.frames > 0 {
        encoder.set_animated(how.frames, 0).unwrap();
        encoder.set_frame_delay(1, 10).unwrap();
    }
    let mut writer = encoder.write_header().unwrap();
    let bytes = if how.clear { dots.rgba() } else { dots.rgb() };
    for _ in 0..how.frames.max(1) {
        writer.write_image_data(&bytes).unwrap();
    }
    writer.finish().unwrap();
    to
}

/// With rows of one colour, so that it is soon made however large it is.
pub fn plain_png((w, h): (u32, u32), gray: u8) -> Vec<u8> {
    use std::io::Write;
    let mut to = Vec::new();
    let mut encoder = png::Encoder::new(&mut to, w, h);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fastest);
    let mut writer = encoder.write_header().unwrap();
    let mut stream = writer.stream_writer_with_size(1 << 20).unwrap();
    let row = vec![gray; w as usize];
    for _ in 0..h {
        stream.write_all(&row).unwrap();
    }
    stream.finish().unwrap();
    writer.finish().unwrap();
    to
}

pub fn webp(dots: &Dots, clear: bool, notes: Option<&[u8]>, icc: Option<&[u8]>) -> Vec<u8> {
    let mut to = Vec::new();
    let mut encoder = image_webp::WebPEncoder::new(&mut to);
    if let Some(notes) = notes {
        encoder.set_exif_metadata(notes.to_vec());
    }
    if let Some(icc) = icc {
        encoder.set_icc_profile(icc.to_vec());
    }
    let (w, h) = dots.size;
    let (bytes, how) = if clear {
        (dots.rgba(), image_webp::ColorType::Rgba8)
    } else {
        (dots.rgb(), image_webp::ColorType::Rgb8)
    };
    encoder.encode(&bytes, w, h, how).unwrap();
    to
}

/// One that is seen through where the dots are; each frame is the same but for its first dot.
pub fn gif(dots: &Dots, frames: usize, interlaced: bool) -> Vec<u8> {
    let (w, h) = (dots.size.0 as u16, dots.size.1 as u16);
    let mut list: Vec<[u8; 4]> = Vec::new();
    let mut each: Vec<u8> = Vec::new();
    for dot in &dots.dots {
        let n = list.iter().position(|c| c == dot).unwrap_or_else(|| {
            list.push(*dot);
            list.len() - 1
        });
        each.push(n as u8);
    }
    let colours: Vec<u8> = list.iter().flat_map(|c| [c[0], c[1], c[2]]).collect();
    let clear = list.iter().position(|c| c[3] == 0).map(|n| n as u8);
    if interlaced {
        let row = usize::from(w);
        let passes = [(0, 8), (4, 8), (2, 4), (1, 2)];
        let rows = passes
            .iter()
            .flat_map(|(from, by)| (*from..usize::from(h)).step_by(*by));
        each = rows.flat_map(|y| each[y * row..][..row].to_vec()).collect();
    }
    let mut to = Vec::new();
    let mut encoder = gif::Encoder::new(&mut to, w, h, &colours).unwrap();
    for n in 0..frames {
        let mut frame = gif::Frame::from_indexed_pixels(w, h, each.clone(), clear);
        frame.interlaced = interlaced;
        frame.buffer.to_mut()[0] ^= (n > 0) as u8;
        encoder.write_frame(&frame).unwrap();
    }
    drop(encoder);
    to
}

/// From the last row on, as they mostly are.
pub fn bmp(dots: &Dots) -> Vec<u8> {
    let (w, h) = dots.size;
    let mut rows = Vec::new();
    for row in dots.dots.chunks(w as usize).rev() {
        rows.extend(row.iter().flat_map(|d| [d[2], d[1], d[0]]));
        rows.resize(rows.len().next_multiple_of(4), 0);
    }
    let mut to = b"BM".to_vec();
    let numbers = [
        54 + rows.len() as u32,
        0,
        54,
        40,
        w,
        h,
        1 | 24 << 16,
        0,
        0,
        0,
        0,
        0,
        0,
    ];
    to.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
    to.extend(rows);
    to
}

/// Each page is one strip, not packed.
pub fn tiff(pages: &[Dots], turn: Option<u16>) -> Vec<u8> {
    tiff_so(pages, turn, None)
}

pub fn tiff_so(pages: &[Dots], turn: Option<u16>, icc: Option<&[u8]>) -> Vec<u8> {
    let mut to = b"II\x2A\0\0\0\0\0".to_vec();
    let mut link = 4;
    for page in pages {
        let (w, h) = page.size;
        let rows = page.rgb();
        let at = to.len() as u32;
        to.extend(&rows);
        to.resize(to.len().next_multiple_of(2), 0);
        let bits = to.len() as u32;
        to.extend([8, 0, 8, 0, 8, 0]);
        let profile = to.len() as u32;
        to.extend(icc.unwrap_or_default());
        to.resize(to.len().next_multiple_of(2), 0);
        let list = to.len() as u32;
        to[link..link + 4].copy_from_slice(&list.to_le_bytes());
        let mut entries = vec![
            (256, 4, 1, w),
            (257, 4, 1, h),
            (258, 3, 3, bits),
            (259, 3, 1, 1),
            (262, 3, 1, 2),
            (273, 4, 1, at),
            (277, 3, 1, 3),
            (278, 4, 1, h),
            (279, 4, 1, rows.len() as u32),
        ];
        entries.extend(turn.map(|t| (274, 3, 1, u32::from(t))));
        entries.extend(icc.map(|icc| (34_675, 7, icc.len() as u32, profile)));
        entries.sort();
        to.extend((entries.len() as u16).to_le_bytes());
        for (tag, kind, count, value) in entries {
            to.extend((tag as u16).to_le_bytes());
            to.extend((kind as u16).to_le_bytes());
            to.extend(count.to_le_bytes());
            to.extend(value.to_le_bytes());
        }
        link = to.len();
        to.extend([0; 4]);
    }
    to
}

/// Each picture as a PNG, or as Windows had them before.
pub fn ico(pictures: &[(Dots, bool)]) -> Vec<u8> {
    let mut to = vec![0, 0, 1, 0];
    to.extend((pictures.len() as u16).to_le_bytes());
    let mut rest = Vec::new();
    for (dots, is_png) in pictures {
        let (w, h) = dots.size;
        let one = if *is_png {
            png(
                dots,
                Png {
                    clear: true,
                    ..Png::default()
                },
            )
        } else {
            let numbers = [40, w, h * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0];
            let mut one: Vec<u8> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
            for row in dots.dots.chunks(w as usize).rev() {
                one.extend(row.iter().flat_map(|d| [d[2], d[1], d[0], d[3]]));
            }
            one.resize(one.len() + (w.next_multiple_of(32) / 8 * h) as usize, 0);
            one
        };
        to.extend([w as u8, h as u8, 0, 0, 1, 0, 32, 0]);
        to.extend((one.len() as u32).to_le_bytes());
        to.extend(((6 + 16 * pictures.len() + rest.len()) as u32).to_le_bytes());
        rest.extend(one);
    }
    to.extend(rest);
    to
}

/// What came out of it again.
pub fn unpng(bytes: &[u8]) -> Dots {
    let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
    let mut dots = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut dots).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    Dots {
        size: (info.width, info.height),
        dots: dots.as_chunks::<4>().0.to_vec(),
    }
}

/// One picture of a film: where it is, and what is said of it in the numbers of its format.
#[derive(Clone)]
pub struct Step {
    pub at: (u32, u32),
    pub dots: Dots,
    /// GIF: hundredths of a second. PNG and WebP: thousandths.
    pub time: u16,
    /// GIF: how it goes. PNG: the same from 0 on. WebP: 1 if it goes.
    pub goes: u8,
    /// What is under it is seen where it is clear. A GIF is always so.
    pub over: bool,
}

/// `again`: how often after the first time, 0 for ever. None if it says nothing.
pub fn gif_film(size: (u32, u32), steps: &[Step], again: Option<u16>) -> Vec<u8> {
    let mut to = Vec::new();
    let (w, h) = (size.0 as u16, size.1 as u16);
    let mut encoder = gif::Encoder::new(&mut to, w, h, &[]).unwrap();
    if let Some(n) = again {
        let how = if n == 0 {
            gif::Repeat::Infinite
        } else {
            gif::Repeat::Finite(n)
        };
        encoder.set_repeat(how).unwrap();
    }
    for step in steps {
        let mut list: Vec<[u8; 4]> = Vec::new();
        let mut each = Vec::new();
        for dot in &step.dots.dots {
            let n = list.iter().position(|c| c == dot).unwrap_or_else(|| {
                list.push(*dot);
                list.len() - 1
            });
            each.push(n as u8);
        }
        let colours: Vec<u8> = list.iter().flat_map(|c| [c[0], c[1], c[2]]).collect();
        let clear = list.iter().position(|c| c[3] == 0).map(|n| n as u8);
        let (w, h) = (step.dots.size.0 as u16, step.dots.size.1 as u16);
        let mut frame = gif::Frame::from_palette_pixels(w, h, each, colours, clear);
        (frame.left, frame.top) = (step.at.0 as u16, step.at.1 as u16);
        frame.delay = step.time;
        frame.dispose = gif::DisposalMethod::from_u8(step.goes).unwrap();
        encoder.write_frame(&frame).unwrap();
    }
    drop(encoder);
    to
}

/// `plays`: 0 for ever. `other`: what is seen by who knows of no film, and is no part of it.
pub fn png_film(size: (u32, u32), steps: &[Step], plays: u32, other: Option<&Dots>) -> Vec<u8> {
    let mut to = Vec::new();
    let mut encoder = png::Encoder::new(&mut to, size.0, size.1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_animated(steps.len() as u32, plays).unwrap();
    encoder.set_sep_def_img(other.is_some()).unwrap();
    let mut writer = encoder.write_header().unwrap();
    if let Some(other) = other {
        writer.write_image_data(&other.rgba()).unwrap();
    }
    for (n, step) in steps.iter().enumerate() {
        if n > 0 || other.is_some() {
            writer.reset_frame_position().unwrap();
            let (w, h) = step.dots.size;
            writer.set_frame_dimension(w, h).unwrap();
            writer.set_frame_position(step.at.0, step.at.1).unwrap();
        }
        writer.set_frame_delay(step.time, 1_000).unwrap();
        let goes = [
            png::DisposeOp::None,
            png::DisposeOp::Background,
            png::DisposeOp::Previous,
        ];
        writer.set_dispose_op(goes[usize::from(step.goes)]).unwrap();
        let blend = if step.over {
            png::BlendOp::Over
        } else {
            png::BlendOp::Source
        };
        writer.set_blend_op(blend).unwrap();
        writer.write_image_data(&step.dots.rgba()).unwrap();
    }
    writer.finish().unwrap();
    to
}

/// <https://www.rfc-editor.org/rfc/rfc9649#name-animation>, of what [`webp`] made. `plays`: 0 for ever.
pub fn webp_film(size: (u32, u32), steps: &[Step], plays: u16) -> Vec<u8> {
    let mut inside = Vec::new();
    for step in steps {
        inside.extend(webp_step(step));
    }
    webp_around(size, plays, &inside)
}

pub fn webp_step(step: &Step) -> Vec<u8> {
    let three = |n: u32| n.to_le_bytes()[..3].to_vec();
    let one = webp(&step.dots, true, None, None);
    let (w, h) = step.dots.size;
    let mut piece = [three(step.at.0 / 2), three(step.at.1 / 2)].concat();
    piece.extend([three(w - 1), three(h - 1), three(step.time.into())].concat());
    piece.push(step.goes | u8::from(!step.over) << 1);
    // Without what says that it is a file.
    piece.extend(&one[12..]);
    let mut all = b"ANMF".to_vec();
    all.extend((piece.len() as u32).to_le_bytes());
    all.extend(piece);
    all
}

pub fn webp_around(size: (u32, u32), plays: u16, steps: &[u8]) -> Vec<u8> {
    let mut all = b"RIFF\0\0\0\0WEBPVP8X\x0A\0\0\0\x12\0\0\0".to_vec();
    all.extend(&(size.0 - 1).to_le_bytes()[..3]);
    all.extend(&(size.1 - 1).to_le_bytes()[..3]);
    all.extend(b"ANIM\x06\0\0\0\0\0\0\0");
    all.extend(plays.to_le_bytes());
    all.extend(steps);
    let length = (all.len() - 8) as u32;
    all[4..8].copy_from_slice(&length.to_le_bytes());
    all
}

/// How many pictures one has, how often they are seen, and how long that takes.
pub fn webp_time(path: &std::path::Path) -> (u32, u32, std::time::Duration) {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).unwrap();
    file.seek(SeekFrom::Start(12)).unwrap();
    let (mut count, mut plays, mut ms) = (0, 1, 0);
    let mut head = [0; 8];
    while file.read_exact(&mut head).is_ok() {
        let length = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
        let mut inside = vec![0; length.min(16) as usize];
        file.read_exact(&mut inside).unwrap();
        match &head[..4] {
            b"ANIM" => plays = u16::from_le_bytes([inside[4], inside[5]]).into(),
            b"ANMF" => {
                count += 1;
                ms += u32::from_le_bytes([inside[12], inside[13], inside[14], 0]);
            }
            _ => {}
        }
        let rest = length + (length & 1) - inside.len() as u32;
        file.seek(SeekFrom::Current(rest.into())).unwrap();
    }
    let time = std::time::Duration::from_millis((ms * plays).into());
    (count, plays, time)
}

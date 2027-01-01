//! Pictures of kinds that are written by hand: each is short to write, and Windows does none of them as well.

use std::borrow::Cow;
use std::path::Path;

use crate::picture::Picture;
use crate::{Failed, Result, To};

pub fn save(from: Picture, to: To, out: &Path) -> Result<()> {
    let made = match to {
        To::Bmp => bmp(&from)?,
        To::Ico => ico(&from)?,
        To::GifPicture => gif(&from)?,
        _ => svg(from)?,
    };
    Ok(std::fs::write(out, made)?)
}

/// A header that says how the rows are, which begin with the last.
fn rows_head(width: u32, height: u32, bits: u16, bytes: u32) -> Vec<u8> {
    let mut all = 40_u32.to_le_bytes().to_vec();
    all.extend(width.to_le_bytes());
    all.extend(height.to_le_bytes());
    all.extend(1_u16.to_le_bytes());
    all.extend(bits.to_le_bytes());
    all.extend(0_u32.to_le_bytes());
    all.extend(bytes.to_le_bytes());
    all.extend([0; 16]);
    all
}

/// Three colours each. What can be seen through is white: most programs show nothing of it.
fn bmp(from: &Picture) -> Result<Vec<u8>> {
    const HEAD: usize = 14 + 40;
    let (width, height) = from.size;
    let row = (width as usize * 3).next_multiple_of(4);
    let bytes = row * height as usize;
    let whole = u32::try_from(HEAD + bytes).map_err(|_| Failed::TooLarge)?;
    let mut all = Vec::with_capacity(whole as usize);
    all.extend(b"BM");
    all.extend(whole.to_le_bytes());
    all.extend([0; 4]);
    all.extend((HEAD as u32).to_le_bytes());
    all.extend(rows_head(width, height, 24, bytes as u32));
    all.resize(whole as usize, 0);
    let mut rows = all[HEAD..].chunks_exact_mut(row).rev();
    from.rgba_rows(|line| {
        let dest = rows.next().unwrap();
        for (pixel, [r, g, b, a]) in dest.as_chunks_mut::<3>().0.iter_mut().zip(line) {
            let on = |c: &u8| {
                let (c, a) = (u32::from(*c), u32::from(*a));
                ((c * a + 255 * (255 - a) + 127) / 255) as u8
            };
            *pixel = [on(b), on(g), on(r)];
        }
    })?;
    Ok(all)
}

/// Each size Windows asks for that is not larger than the picture is, at least one.
fn ico(from: &Picture) -> Result<Vec<u8>> {
    const SIDES: [u32; 6] = [256, 128, 64, 48, 32, 16];
    let long = from.size.0.max(from.size.1);
    let mut sides: Vec<u32> = SIDES.into_iter().filter(|s| *s <= long).collect();
    if sides.is_empty() {
        sides.push(long);
    }
    let square = from.squares()?;
    let mut pictures = Vec::new();
    for &side in &sides {
        let picture = square(side)?;
        pictures.push(match side {
            // As rows it would be a quarter of a megabyte.
            256 => picture.whole(false)?,
            _ => icon_rows(side, &picture.rgba()?),
        });
    }
    drop(square);
    let mut all = vec![0, 0, 1, 0];
    all.extend((sides.len() as u16).to_le_bytes());
    let mut at = 6 + 16 * sides.len();
    for (side, picture) in sides.iter().zip(&pictures) {
        // 256 is said as 0.
        all.extend([*side as u8, *side as u8, 0, 0, 1, 0, 32, 0]);
        all.extend((picture.len() as u32).to_le_bytes());
        all.extend((at as u32).to_le_bytes());
        at += picture.len();
    }
    all.extend(pictures.concat());
    Ok(all)
}

/// Said to be twice as high: after the colours it is said once more what is not to be seen, a bit each.
fn icon_rows(side: u32, rgba: &[u8]) -> Vec<u8> {
    let bits = (side as usize).div_ceil(32) * 4;
    let bytes = side as usize * (side as usize * 4 + bits);
    let mut all = rows_head(side, side * 2, 32, bytes as u32);
    let rows = || rgba.chunks_exact(side as usize * 4).rev();
    for row in rows() {
        all.extend(
            row.as_chunks::<4>()
                .0
                .iter()
                .flat_map(|[r, g, b, a]| [*b, *g, *r, *a]),
        );
    }
    for row in rows() {
        let start = all.len();
        all.resize(start + bits, 0);
        for (n, dot) in row.as_chunks::<4>().0.iter().enumerate() {
            if dot[3] == 0 {
                all[start + n / 8] |= 0x80 >> (n % 8);
            }
        }
    }
    all
}

/// At most 256 colours, one of which may be none.
fn gif(from: &Picture) -> Result<Vec<u8>> {
    let (width, height) = from.size;
    let side = |n: u32| u16::try_from(n).map_err(|_| Failed::TooLarge);
    let (wide, high) = (side(width)?, side(height)?);
    let mut rgba = from.rgba()?;
    // It is seen, or it is not.
    for dot in rgba.as_chunks_mut::<4>().0 {
        *dot = match dot[3] {
            128.. => [dot[0], dot[1], dot[2], 255],
            _ => [0; 4],
        };
    }
    let image = tinyimg_core::Image::new(width, height, rgba).ok_or(Failed::Damaged)?;
    let made = tinyimg_core::quantize(&image, 0.8);
    let colours: Vec<u8> = made
        .palette
        .iter()
        .flat_map(|c| [c[0], c[1], c[2]])
        .collect();
    let mut frame = gif::Frame::default();
    (frame.width, frame.height) = (wide, high);
    frame.transparent = made.palette.iter().position(|c| c[3] == 0).map(|n| n as u8);
    frame.buffer = Cow::Owned(made.indices);
    let mut all = Vec::new();
    let mut write = || -> std::result::Result<(), gif::EncodingError> {
        gif::Encoder::new(&mut all, wide, high, &colours)?.write_frame(&frame)
    };
    write().map_err(|_| Failed::Damaged)?;
    Ok(all)
}

/// The picture itself, in a frame that programs for drawings open. Its dots do not become lines.
fn svg(from: Picture) -> Result<Vec<u8>> {
    let (width, height) = from.size;
    let is_photo = from.is_lossy && !from.clear;
    // Not everything that opens it would look for the colours the picture says it has.
    let picture = from.plain()?.whole(is_photo)?;
    let kind = if is_photo { "jpeg" } else { "png" };
    let mut all = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" \
         viewBox=\"0 0 {width} {height}\"><image width=\"{width}\" height=\"{height}\" \
         href=\"data:image/{kind};base64,"
    );
    all.push_str(&documents::html::base64(&picture));
    all.push_str("\"/></svg>\n");
    Ok(all.into_bytes())
}

#[test]
fn bitmap_rows_run_backwards_across_pieces() {
    // 1023 RGBA rows fit in 4 MiB. The last row goes first, with one byte of padding.
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, 1025, 1024);
    encoder.set_color(png::ColorType::Rgba);
    let mut dots = Vec::new();
    for y in 0..1024_u16 {
        let [lo, hi] = y.to_le_bytes();
        dots.extend([lo, hi, 20, 255].repeat(1024));
        dots.extend([0, 100, 200, 128]);
    }
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&dots)
        .unwrap();
    let picture = crate::picture::of_bytes(png).unwrap().open(0).unwrap();
    let made = bmp(&picture).unwrap();
    assert_eq!(made.len(), 54 + 1024 * 3076);
    for (y, row) in made[54..].as_chunks::<3076>().0.iter().rev().enumerate() {
        let [lo, hi] = (y as u16).to_le_bytes();
        assert_eq!(row[..3072], [20, hi, lo].repeat(1024));
        assert_eq!(row[3072..], [227, 177, 127, 0]);
    }
}

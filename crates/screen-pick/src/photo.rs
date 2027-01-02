//! A picture of the whole desktop, and what is cut out of it.

use std::io;
use std::ptr::null_mut;

use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, GetDC,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, CAPTUREBLT, DIB_RGB_COLORS, HBITMAP,
    HDC, HGDIOBJ, ROP_CODE, SRCCOPY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

use crate::tree::Rect;

/// The longest side of what is given out: a model is shown no more anyway.
pub const LONGEST: usize = 2_000;
/// Bytes of it at most: the services take 5 MB as text, which is a third longer.
pub const LARGEST: usize = 3_000_000;

/// A bitmap that can be drawn with and read, blue, green, red and nothing for each dot.
pub struct Canvas {
    pub dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    dots: *mut u8,
    pub width: i32,
    pub height: i32,
}

impl Canvas {
    pub fn new(width: i32, height: i32) -> io::Result<Canvas> {
        if width <= 0 || height <= 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // From the top down.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..BITMAPINFOHEADER::default()
            },
            ..BITMAPINFO::default()
        };
        // SAFETY: all that is made is this one's, and is given back when it goes.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let mut dots = null_mut();
            let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut dots, None, 0);
            let bitmap = match bitmap {
                Ok(bitmap) if !dots.is_null() => bitmap,
                _ => {
                    let _ = DeleteDC(dc);
                    return Err(io::ErrorKind::OutOfMemory.into());
                }
            };
            let before = SelectObject(dc, bitmap.into());
            Ok(Canvas {
                dc,
                bitmap,
                before,
                dots: dots.cast(),
                width,
                height,
            })
        }
    }

    pub fn dots(&self) -> &[u8] {
        // SAFETY: it is as long as it was made, and what was drawn to it is there after the flush.
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.dots, self.width as usize * self.height as usize * 4)
        }
    }

    pub fn dots_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above, and nobody else has it.
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(
                self.dots,
                self.width as usize * self.height as usize * 4,
            )
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: made in `new`, and nobody uses them any more.
        unsafe {
            SelectObject(self.dc, self.before);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

pub struct Photo {
    /// Where it is on the desktop.
    pub place: Rect,
    pub light: Canvas,
}

impl Photo {
    /// For a thread that is told the true size of each screen.
    pub fn take() -> io::Result<Photo> {
        // SAFETY: only asks; the screen's own context is given back.
        unsafe {
            let (left, top) = (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
            );
            let (width, height) = (
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            );
            let light = Canvas::new(width, height)?;
            let screen = GetDC(None);
            let how = ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0);
            let done = BitBlt(light.dc, 0, 0, width, height, Some(screen), left, top, how);
            ReleaseDC(None, screen);
            done?;
            let place = Rect {
                left,
                top,
                right: left + width,
                bottom: top + height,
            };
            Ok(Photo { place, light })
        }
    }

    /// The same, less bright.
    pub fn dark(&self) -> io::Result<Canvas> {
        let mut dark = Canvas::new(self.light.width, self.light.height)?;
        for (to, from) in dark.dots_mut().iter_mut().zip(self.light.dots()) {
            *to = (u16::from(*from) * 9 / 16) as u8;
        }
        Ok(dark)
    }

    /// `place` of it, with a frame of `line` dots around `frame`.
    pub fn cut(&self, place: &Rect, frame: Option<(&Rect, i32)>) -> io::Result<Cut> {
        let place = place.within(&self.place);
        if place.is_empty() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let (width, height) = (place.width() as usize, place.height() as usize);
        let (row, left) = (
            self.light.width as usize * 4,
            (place.left - self.place.left) as usize * 4,
        );
        let top = (place.top - self.place.top) as usize;
        let mut dots = Vec::with_capacity(width * height * 3);
        for line in self.light.dots().chunks_exact(row).skip(top).take(height) {
            for dot in line[left..left + width * 4].as_chunks::<4>().0 {
                dots.extend([dot[2], dot[1], dot[0]]);
            }
        }
        if let Some((frame, line)) = frame {
            let outer = Rect {
                left: frame.left - line - 1,
                top: frame.top - line - 1,
                right: frame.right + line + 1,
                bottom: frame.bottom + line + 1,
            };
            let inner = Rect {
                left: frame.left - 1,
                top: frame.top - 1,
                right: frame.right + 1,
                bottom: frame.bottom + 1,
            };
            let all = outer.within(&place);
            for y in all.top..all.bottom {
                for x in (all.left..all.right).filter(|x| !inner.has(*x, y)) {
                    let at = (y - place.top) as usize * width + (x - place.left) as usize;
                    dots[at * 3..][..3].copy_from_slice(&[255, 32, 48]);
                }
            }
        }
        Ok(Cut {
            dots,
            width,
            height,
        })
    }
}

/// A piece of the picture: red, green and blue for each dot.
pub struct Cut {
    dots: Vec<u8>,
    width: usize,
    height: usize,
}

impl Cut {
    /// A PNG with no side longer than `side` and of no more than `bytes`, and how large the picture is.
    pub fn png(&self, side: usize, bytes: usize) -> io::Result<(Vec<u8>, u32, u32)> {
        let mut side = side;
        loop {
            let (small, w, h) = shrunk(&self.dots, self.width, self.height, side);
            let png = png(&small, w, h)?;
            if png.len() <= bytes || side < 400 {
                return Ok((png, w as u32, h as u32));
            }
            side = w.max(h) * 7 / 10;
        }
    }
}

/// As large as fits in `side`; each dot is the middle of those it stands for.
fn shrunk(
    dots: &[u8],
    width: usize,
    height: usize,
    side: usize,
) -> (std::borrow::Cow<'_, [u8]>, usize, usize) {
    let long = width.max(height);
    if long <= side {
        return (dots.into(), width, height);
    }
    let fit = |n: usize| (n * side / long).max(1);
    let (w, h) = (fit(width), fit(height));
    let mut out = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        let rows = y * height / h..((y + 1) * height / h).max(y * height / h + 1);
        for x in 0..w {
            let columns = x * width / w..((x + 1) * width / w).max(x * width / w + 1);
            let mut sum = [0_u32; 3];
            for row in rows.clone() {
                for dot in dots[(row * width + columns.start) * 3..][..columns.len() * 3]
                    .as_chunks::<3>()
                    .0
                {
                    for (sum, part) in sum.iter_mut().zip(dot) {
                        *sum += u32::from(*part);
                    }
                }
            }
            let count = (rows.len() * columns.len()) as u32;
            out.extend(sum.map(|s| (s / count) as u8));
        }
    }
    (out.into(), w, h)
}

fn png(dots: &[u8], width: usize, height: usize) -> io::Result<Vec<u8>> {
    let mut file = Vec::new();
    let mut png = png::Encoder::new(&mut file, width as u32, height as u32);
    png.set_color(png::ColorType::Rgb);
    png.set_compression(png::Compression::Fast);
    png.write_header()?.write_image_data(dots)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(width: i32, height: i32, mut dot: impl FnMut(i32, i32) -> [u8; 3]) -> Photo {
        let mut light = Canvas::new(width, height).unwrap();
        for (i, to) in light
            .dots_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            let [r, g, b] = dot(i as i32 % width, i as i32 / width);
            *to = [b, g, r, 0];
        }
        // Left of the first screen.
        let place = Rect {
            left: -10,
            top: 5,
            right: width - 10,
            bottom: height + 5,
        };
        Photo { place, light }
    }

    fn cut(photo: &Photo, place: &Rect, frame: Option<(&Rect, i32)>) -> (Vec<u8>, u32, u32) {
        photo
            .cut(place, frame)
            .unwrap()
            .png(LONGEST, LARGEST)
            .unwrap()
    }

    fn read(png: &[u8]) -> (Vec<u8>, usize) {
        let mut reader = png::Decoder::new(io::Cursor::new(png)).read_info().unwrap();
        let mut dots = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut dots).unwrap();
        let width = reader.info().width as usize;
        (dots, width)
    }

    #[test]
    fn what_is_cut_out_is_in_its_place_and_its_colours() {
        let photo = photo(40, 30, |x, y| [x as u8, y as u8, 200]);
        let place = Rect {
            left: 0,
            top: 10,
            right: 8,
            bottom: 14,
        };
        let (png, w, h) = cut(&photo, &place, None);
        assert_eq!((w, h), (8, 4));
        let (dots, width) = read(&png);
        assert_eq!(dots[..3], [10, 5, 200]);
        assert_eq!(dots[(3 * width + 7) * 3..], [17, 8, 200]);
        // What is past the edge is left out.
        let past = Rect {
            left: -100,
            top: 0,
            right: -5,
            bottom: 10,
        };
        assert_eq!(
            {
                let (_, w, h) = cut(&photo, &past, None);
                (w, h)
            },
            (5, 5)
        );
        assert!(photo.cut(&Rect::default(), None).is_err());
    }

    #[test]
    fn the_frame_is_around_it_and_covers_none_of_it() {
        let photo = photo(40, 30, |_, _| [0; 3]);
        let control = Rect {
            left: 0,
            top: 15,
            right: 10,
            bottom: 20,
        };
        let (png, ..) = cut(&photo, &photo.place, Some((&control, 2)));
        let (dots, width) = read(&png);
        let at = |x: i32, y: i32| dots[((y - 5) as usize * width + (x + 10) as usize) * 3];
        for (x, y) in [(0, 15), (9, 19), (-1, 17), (10, 17)] {
            assert_eq!(at(x, y), 0, "{x} {y}");
        }
        for (x, y) in [(-2, 17), (-3, 17), (11, 17), (12, 17), (5, 13), (5, 22)] {
            assert_eq!(at(x, y), 255, "{x} {y}");
        }
        assert_eq!(at(-4, 17), 0);
    }

    #[test]
    fn a_large_one_is_made_to_fit() {
        let photo = photo(5_000, 1_000, |x, _| [(x / 20) as u8; 3]);
        let (png, w, h) = cut(&photo, &photo.place, None);
        assert_eq!((w, h), (2_000, 400));
        assert_eq!(read(&png).0[1_000 * 3], 125);
        // Nothing can be left out of this, so that it has to be smaller.
        let mut state = 1_u32;
        let noise = super::tests::photo(2_400, 1_200, |_, _| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [_, r, g, b] = state.to_le_bytes();
            [r, g, b]
        });
        let (png, w, h) = cut(&noise, &noise.place, None);
        assert!(
            png.len() <= LARGEST && w < 2_000 && h * 2 == w,
            "{} {w} {h}",
            png.len()
        );
    }
}

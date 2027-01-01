//! One picture as dots, for a program that changes them itself: in from whatever Windows can read, and out as a PNG or a JPEG
//! that says nothing of where and with what it was taken.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::picture::{self, Picture, Pictures};
use crate::{place, Failed, Go, Result};

/// Larger ones are for a program that does not hold all of it: each dot is four bytes, and is there more than once.
pub const MAX_DOTS: u64 = 210_000_000;

pub struct Photo {
    pub width: u32,
    pub height: u32,
    /// Rows from the top, the right way up, in the colours of a screen. How much is seen of a dot is beside its colour.
    pub rgba: Vec<u8>,
    /// Something may be seen through.
    pub clear: bool,
    /// As a JPEG it loses no more that is seen.
    pub lossy: bool,
    /// How many there are in the file. This is the first.
    pub count: usize,
}

/// One that moves fails with [`Failed::Moves`].
pub fn read(path: &Path) -> Result<Photo> {
    first(&picture::read(path)?, false)
}

/// The same of what is in memory, as from the clipboard.
pub fn of_bytes(bytes: Vec<u8>) -> Result<Photo> {
    // Some programs put a bitmap there that says of every dot that it cannot be seen, and do not mean it.
    let ghost = bytes.starts_with(b"BM");
    first(&picture::of_bytes(bytes)?, ghost)
}

/// A `ghost` is one of which nothing could be seen, and that is taken for whole then.
fn first(all: &Pictures, ghost: bool) -> Result<Photo> {
    if all.moves() {
        return Err(Failed::Moves);
    }
    let one = all.open(0)?;
    let (width, height) = one.size;
    if u64::from(width) * u64::from(height) > MAX_DOTS {
        return Err(Failed::TooLarge);
    }
    let mut rgba = one.rgba()?;
    let mut clear = one.clear;
    let dots = || rgba.as_chunks::<4>().0.iter();
    if clear && ghost && dots().all(|d| d[3] == 0) {
        rgba.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        clear = false;
    } else if clear {
        clear = dots().any(|d| d[3] < 255);
    }
    Ok(Photo {
        width,
        height,
        rgba,
        clear,
        lossy: one.is_lossy,
        count: all.count(),
    })
}

/// Dots, as [`Photo`] has them, as a file in memory. In a JPEG what can be seen through is white.
pub fn coded(rgba: &[u8], size: (u32, u32), clear: bool, jpeg: bool) -> Result<Vec<u8>> {
    if jpeg && size.0.max(size.1) > picture::MAX_JPEG {
        return Err(Failed::TooLarge);
    }
    Picture::of_dots(rgba, size, clear)?.whole(jpeg)
}

/// Puts such a file beside `original`, which need not be there, with `more` at the end of its name. No file is replaced.
pub fn beside(original: &Path, more: &str, file: &[u8], jpeg: bool) -> Result<PathBuf> {
    let never = AtomicBool::new(false);
    let extension = if jpeg { "jpg" } else { "png" };
    place::named(&[original], more, extension, &Go(&never), |to| {
        Ok(std::fs::write(to, file)?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3 by 2, each dot another.
    fn dots() -> Vec<u8> {
        (0..6u8)
            .flat_map(|n| [n * 40, 255 - n * 40, 7, 255])
            .collect()
    }

    #[test]
    fn dots_come_back_as_they_went() {
        let file = coded(&dots(), (3, 2), false, false).unwrap();
        let back = of_bytes(file).unwrap();
        assert_eq!((back.width, back.height, back.count), (3, 2, 1));
        assert_eq!(back.rgba, dots());
        assert!(!back.clear && !back.lossy);

        let mut half = dots();
        half[3] = 0;
        let back = of_bytes(coded(&half, (3, 2), true, false).unwrap()).unwrap();
        assert!(back.clear);
        assert_eq!((back.rgba[3], back.rgba[7]), (0, 255));
    }

    #[test]
    fn a_jpeg_is_white_where_nothing_is() {
        let clear = [0; 16 * 16 * 4];
        let file = coded(&clear, (16, 16), true, true).unwrap();
        let back = of_bytes(file).unwrap();
        assert!(back.lossy && !back.clear);
        assert!(back.rgba.iter().all(|c| *c > 250));
    }

    #[test]
    fn what_cannot_be_seen_at_all_is_taken_for_whole_as_a_bitmap_only() {
        let mut ghost = dots();
        ghost.iter_mut().skip(3).step_by(4).for_each(|a| *a = 0);
        let back = of_bytes(coded(&ghost, (3, 2), true, false).unwrap()).unwrap();
        assert!(back.clear);
        assert!(back.rgba.iter().skip(3).step_by(4).all(|a| *a == 0));

        let image = image::RgbaImage::from_raw(3, 2, ghost).unwrap();
        let mut file = std::io::Cursor::new(Vec::new());
        image.write_to(&mut file, image::ImageFormat::Bmp).unwrap();
        let back = of_bytes(file.into_inner()).unwrap();
        assert!(!back.clear);
        assert!(back.rgba.iter().skip(3).step_by(4).all(|a| *a == 255));
    }

    #[test]
    fn what_moves_is_not_taken() {
        let mut bytes = Vec::new();
        {
            let mut gif = gif::Encoder::new(&mut bytes, 2, 2, &[0, 0, 0, 255, 255, 255]).unwrap();
            let frame = |n| gif::Frame::from_indexed_pixels(2, 2, vec![n; 4], None);
            gif.write_frame(&frame(0)).unwrap();
            assert!(of_bytes(gif.get_ref().to_vec()).is_ok_and(|p| p.width == 2));
            gif.write_frame(&frame(1)).unwrap();
        }
        assert!(matches!(of_bytes(bytes), Err(Failed::Moves)));
    }

    #[test]
    fn no_file_is_replaced() {
        let folder = std::env::temp_dir().join(format!("ft-photo-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let from = folder.join("a.webp");
        let names: Vec<_> = (0..2u8)
            .map(|n| beside(&from, "-编辑", &[n], n == 9).unwrap())
            .collect();
        let has = |n: usize| {
            (
                names[n].file_name().unwrap().to_owned(),
                std::fs::read(&names[n]).unwrap(),
            )
        };
        assert_eq!(has(0), ("a-编辑.png".into(), vec![0]));
        assert_eq!(has(1), ("a-编辑 (1).png".into(), vec![1]));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}

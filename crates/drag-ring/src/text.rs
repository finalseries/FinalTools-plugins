//! Words as dots. Windows draws them four times as large, and what is left when they are made smaller has smooth edges on any
//! colour, which its own way for screens has only on one it knows.

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW, GdiFlush,
    SelectObject, SetBkMode, SetTextColor, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DIB_RGB_COLORS, DT_CALCRECT, DT_CENTER, DT_NOPREFIX,
    FW_MEDIUM, FW_SEMIBOLD, OUT_DEFAULT_PRECIS, TRANSPARENT,
};

const TIMES: i32 = 4;

/// How much of each dot is covered.
#[derive(Default)]
pub struct Mask {
    pub width: u32,
    pub height: u32,
    pub dots: Vec<u8>,
}

/// `size` is that of the letters, in dots. Without memory for it there are no words.
pub fn mask(words: &str, size: f32, strong: bool) -> Mask {
    let mut words: Vec<u16> = words.encode_utf16().collect();
    if words.is_empty() {
        return Mask::default();
    }
    let weight = if strong { FW_SEMIBOLD } else { FW_MEDIUM };
    // SAFETY: what is made is taken down again, and no more is read of the picture than it has.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let font = CreateFontW(
            -(size * TIMES as f32).round() as i32,
            0,
            0,
            0,
            weight.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            w!("Microsoft YaHei UI"),
        );
        let old_font = SelectObject(dc, font.into());
        let how = DT_NOPREFIX | DT_CENTER;
        let mut room = RECT::default();
        DrawTextW(dc, &mut words, &mut room, how | DT_CALCRECT);
        let width = (room.right + TIMES - 1) / TIMES;
        let height = (room.bottom + TIMES - 1) / TIMES;
        let (wide, high) = (width * TIMES, height * TIMES);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: wide,
                biHeight: -high,
                biPlanes: 1,
                biBitCount: 32,
                ..BITMAPINFOHEADER::default()
            },
            ..BITMAPINFO::default()
        };
        let mut bits = std::ptr::null_mut();
        let made = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0);
        let mut mask = Mask::default();
        if let (Ok(picture), false) = (made, bits.is_null()) {
            let old = SelectObject(dc, picture.into());
            SetTextColor(dc, COLORREF(0x00FF_FFFF));
            SetBkMode(dc, TRANSPARENT);
            let mut all = RECT {
                right: wide,
                bottom: high,
                ..RECT::default()
            };
            DrawTextW(dc, &mut words, &mut all, how);
            let _ = GdiFlush();
            let dots = std::slice::from_raw_parts(bits as *const [u8; 4], (wide * high) as usize);
            mask = smaller(dots, width as usize, height as usize);
            SelectObject(dc, old);
            let _ = DeleteObject(picture.into());
        }
        SelectObject(dc, old_font);
        let _ = DeleteObject(font.into());
        let _ = DeleteDC(dc);
        mask
    }
}

fn smaller(dots: &[[u8; 4]], width: usize, height: usize) -> Mask {
    let times = TIMES as usize;
    let one = |x: usize, y: usize| {
        let rows = (0..times).map(|r| (y * times + r) * width * times + x * times);
        let all: u32 = rows
            .flat_map(|at| &dots[at..at + times])
            .map(|d| u32::from(d[1]))
            .sum();
        (all / (times * times) as u32) as u8
    };
    Mask {
        width: width as u32,
        height: height as u32,
        dots: (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| one(x, y))
            .collect(),
    }
}

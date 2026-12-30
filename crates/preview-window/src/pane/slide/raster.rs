//! An opaque slider can be painted in memory, including the two smooth edges, in one pass.
//! Keep the compatible-bitmap path for other pixel formats and for failed transfers.

use super::*;
use windows::Win32::UI::ColorSystem::{SetICMMode, ICM_OFF, ICM_QUERY};

fn bgr(Color(r, g, b): Color) -> u32 {
    u32::from_le_bytes([b, g, r, 0])
}

pub(super) enum Surface<'a> {
    Gdi(HDC),
    Pixels { bits: &'a mut [u32], bounds: Rect },
}

impl Surface<'_> {
    pub(super) fn fill(&mut self, at: Rect, with: Color) {
        match self {
            Self::Gdi(dc) => fill(*dc, to_rect(at), with),
            Self::Pixels { bits, bounds } => {
                let w = bounds.w as usize;
                let left = at.x.clamp(0, bounds.w) as usize;
                let right = (at.x + at.w).clamp(0, bounds.w) as usize;
                let top = at.y.clamp(0, bounds.h) as usize;
                let bottom = (at.y + at.h).clamp(0, bounds.h) as usize;
                for row in bits[top * w..bottom * w].chunks_exact_mut(w) {
                    row[left..right].fill(bgr(with));
                }
            }
        }
    }

    pub(super) fn frame(&mut self, at: Rect, thick: i32, with: Color) {
        match self {
            Self::Gdi(dc) => frame(*dc, at, thick, with),
            Self::Pixels { bits, bounds } => {
                let w = bounds.w as usize;
                let edge = (thick as usize).min(w);
                for (y, row) in bits.chunks_exact_mut(w).enumerate() {
                    if (y as i32) < thick || y as i32 >= at.h - thick {
                        row.fill(bgr(with));
                    } else {
                        row[..edge].fill(bgr(with));
                        row[w - edge..].fill(bgr(with));
                    }
                }
            }
        }
    }

    pub(super) fn blend(&mut self, x: i32, y: i32, Color(r, g, b): Color, part: f64) {
        let mix = |to: u8, under: u8| {
            (f64::from(to) * part + f64::from(under) * (1.0 - part)).round() as u8
        };
        match self {
            // SAFETY: the compatible DC and its bitmap live throughout the draw.
            Self::Gdi(dc) => unsafe {
                let [red, green, blue, _] = GetPixel(*dc, x, y).0.to_le_bytes();
                let color = Color(mix(r, red), mix(g, green), mix(b, blue));
                SetPixel(*dc, x, y, reference(color));
            },
            Self::Pixels { bits, bounds } => {
                if (0..bounds.w).contains(&x) && (0..bounds.h).contains(&y) {
                    let pixel = &mut bits[(y * bounds.w + x) as usize];
                    let [blue, green, red, _] = pixel.to_le_bytes();
                    *pixel = bgr(Color(mix(r, red), mix(g, green), mix(b, blue)));
                }
            }
        }
    }
}

fn suitable(dc: HDC) -> bool {
    // SAFETY: these only query the caller's DC and any selected bitmap.
    unsafe {
        let kind = OBJ_TYPE(GetObjectType(HGDIOBJ(dc.0)) as i32);
        if (kind != OBJ_DC && kind != OBJ_MEMDC)
            || GetDeviceCaps(Some(dc), TECHNOLOGY) != DT_RASDISPLAY as i32
            || GetDeviceCaps(Some(dc), BITSPIXEL) != 32
            || GetDeviceCaps(Some(dc), PLANES) != 1
            || GetDeviceCaps(Some(dc), RASTERCAPS) & RC_DIBTODEV as i32 == 0
            || GetMapMode(dc) != MM_TEXT
            || GetGraphicsMode(dc) != GM_COMPATIBLE.0
            || GetLayout(dc) != 0
            || SetICMMode(dc, ICM_QUERY) != ICM_OFF.0
        {
            return false;
        }
        if kind == OBJ_DC {
            return true;
        }
        // WM_PRINTCLIENT may supply a bitmap unlike the display, even a monochrome one.
        let mut dib = DIBSECTION::default();
        let size = GetObjectW(
            GetCurrentObject(dc, OBJ_BITMAP),
            size_of::<DIBSECTION>() as i32,
            Some((&raw mut dib).cast()),
        );
        dib.dsBm.bmPlanes == 1
            && dib.dsBm.bmBitsPixel == 32
            && (size == size_of::<BITMAP>() as i32
                || (size == size_of::<DIBSECTION>() as i32 && dib.dsBmih.biCompression == BI_RGB.0))
    }
}

pub(super) fn paint_slider(to: HDC, at: Rect, back: Color, draw: impl FnOnce(Surface)) -> bool {
    let Rect { w, h, .. } = at;
    // The client rectangle starts at (0, 0). Bound both arithmetic and storage (8 MiB).
    if !(1..=8192).contains(&w) || !(1..=256).contains(&h) || !suitable(to) {
        return false;
    }
    let count = (w * h) as usize;
    let mut bits = Vec::new();
    if bits.try_reserve_exact(count).is_err() {
        return false;
    }
    bits.resize(count, bgr(back));
    draw(Surface::Pixels {
        bits: &mut bits,
        bounds: at,
    });
    let info = bitmap_info(w, h);
    // SAFETY: h top-down rows of w BGRX pixels, already DWORD-sized. GDI clips to the DC.
    unsafe {
        SetDIBitsToDevice(
            to,
            0,
            0,
            w as u32,
            h as u32,
            0,
            0,
            0,
            h as u32,
            bits.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
        ) == h
    }
}

pub(super) fn bitmap_info(w: i32, h: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

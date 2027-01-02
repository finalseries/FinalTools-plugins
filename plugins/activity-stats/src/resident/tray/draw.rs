//! The picture in the taskbar, and the menu where Windows is dark: a menu of Windows' own is light then all the same. With
//! a contrast theme it has those colours by itself.

use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Accessibility::{MSAAMENUINFO, MSAA_MENU_SIG};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_SELECTED, ODT_MENU};
use windows::Win32::UI::HiDpi::{
    GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi, SystemParametersInfoForDpi,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{taskbar, Face};
use crate::status::State;
use crate::system::Look;

/// Of what needs attention. In a contrast theme it has the colour of the rest: the mark is known by its place, too.
const ATTENTION: u32 = 0xff8c1a;
/// The mark of that, and how much is left out round it: on a square of 16.
const MARK: (f32, f32, f32) = (12.6, 12.6, 2.9);
const APART: f32 = 1.3;

pub struct Icon {
    picture: HICON,
    face: Face,
    wanted: Wanted,
}

/// What it is drawn by besides what it says.
#[derive(Clone, Copy, PartialEq)]
struct Wanted {
    /// 0xRRGGBB.
    color: u32,
    mark: u32,
    /// How many pixels the taskbar has it in.
    size: i32,
}

fn wanted() -> Wanted {
    let (color, mark) = match Look::now().contrast {
        Some(contrast) => (contrast.text, contrast.text),
        None if crate::system::is_taskbar_light() => (0x1a1a1a, ATTENTION),
        None => (0xffffff, ATTENTION),
    };
    // SAFETY: calls by value; the window may be gone by now, and then it is 0.
    let size = unsafe {
        let dpi = taskbar().map_or(0, |window| GetDpiForWindow(window));
        let dpi = if dpi == 0 { GetDpiForSystem() } else { dpi };
        GetSystemMetricsForDpi(SM_CXSMICON, dpi)
    };
    Wanted {
        color,
        mark,
        size: size.clamp(16, 256),
    }
}

/// How far a point is from the edge of the sign for it, and less than 0 within. Each has a shape of its own, none is only
/// another colour (AS-REQ-109).
fn far(state: State, (x, y): (f32, f32)) -> f32 {
    /// From the line between two points.
    fn line((x, y): (f32, f32), (ax, ay): (f32, f32), (bx, by): (f32, f32)) -> f32 {
        let (dx, dy) = (bx - ax, by - ay);
        let along = ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy);
        let along = along.clamp(0., 1.);
        (x - ax - along * dx).hypot(y - ay - along * dy)
    }
    let round = (x - 8.).hypot(y - 8.);
    let at = (x, y);
    match state {
        State::NotStarted => (round - 5.2).abs() - 0.9,
        State::Recording => round - 6.1,
        State::Paused => {
            let bar = |x: f32| line(at, (x, 3.9), (x, 12.1)) - 1.5;
            bar(5.2).min(bar(10.8))
        }
        State::Unable => {
            let one = line(at, (3.7, 3.7), (12.3, 12.3));
            one.min(line(at, (3.7, 12.3), (12.3, 3.7))) - 1.15
        }
    }
}

/// How much of the pixel there the sign has, and how much the mark of what needs attention, of 255.
fn covered(face: Face, x: i32, y: i32, size: i32) -> (u8, u8) {
    let scale = size as f32 / 16.;
    let at = ((x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale);
    let much = |far: f32| (((0.5 - far * scale).clamp(0., 1.)) * 255.).round() as u8;
    let sign = far(face.state, at);
    if !face.attention {
        return (much(sign), 0);
    }
    let mark = (at.0 - MARK.0).hypot(at.1 - MARK.1) - MARK.2;
    (much(sign.max(APART - mark)), much(mark))
}

impl Icon {
    pub fn now(face: Face) -> Option<Icon> {
        let wanted = wanted();
        let size = wanted.size;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                // From the top.
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: the bits are as many as the size says and are written before anything else has them; both pictures are
        // deleted once, after the icon has copies of its own.
        let picture = unsafe {
            let mut bits = std::ptr::null_mut();
            let colors = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let all = std::slice::from_raw_parts_mut(bits.cast::<u32>(), (size * size) as usize);
            for (n, pixel) in all.iter_mut().enumerate() {
                let (x, y) = (n as i32 % size, n as i32 / size);
                let (sign, mark) = covered(face, x, y, size);
                *pixel = match mark {
                    0 => u32::from(sign) << 24 | wanted.color,
                    _ => u32::from(mark) << 24 | wanted.mark,
                };
            }
            // Of no matter: how much there is of each pixel is in the other.
            let mask = CreateBitmap(size, size, 1, 1, None);
            let icon = CreateIconIndirect(&ICONINFO {
                fIcon: true.into(),
                hbmMask: mask,
                hbmColor: colors,
                ..Default::default()
            });
            let _ = DeleteObject(colors.into());
            let _ = DeleteObject(mask.into());
            icon.ok()?
        };
        Some(Icon {
            picture,
            face,
            wanted,
        })
    }

    pub fn is_as_now(&self, face: Face) -> bool {
        (self.face, self.wanted) == (face, wanted())
    }

    pub fn handle(&self) -> HICON {
        self.picture
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: made above, and nothing else destroys it.
        let _ = unsafe { DestroyIcon(self.picture) };
    }
}

const BEHIND: COLORREF = COLORREF(0x002b_2b2b);
const CHOSEN: COLORREF = COLORREF(0x0041_4141);
const TEXT: COLORREF = COLORREF(0x00ff_ffff);

/// What a menu has of each that is drawn here. A screen reader finds the words by what is first in it.
pub struct Items(Vec<MSAAMENUINFO>);

impl Items {
    /// `texts` are to live as long as this.
    pub fn new(texts: &[HSTRING]) -> Items {
        let item = |text: &HSTRING| MSAAMENUINFO {
            dwMSAASignature: MSAA_MENU_SIG as u32,
            cchWText: text.len() as u32,
            pszWText: PWSTR(text.as_ptr().cast_mut()),
        };
        Items(texts.iter().map(item).collect())
    }

    pub fn get(&self, n: usize) -> PCWSTR {
        PCWSTR((&raw const self.0[n]).cast())
    }
}

/// SAFETY: `data` is what [`Items::get`] gave for a menu that is open now, or 0.
unsafe fn text_of(data: usize) -> Option<Vec<u16>> {
    let item = data as *const MSAAMENUINFO;
    // SAFETY: as above.
    let item = unsafe { item.as_ref() }?;
    (item.dwMSAASignature == MSAA_MENU_SIG as u32)
        // SAFETY: as long as it says, and it lives with the menu.
        .then(|| unsafe { item.pszWText.as_wide() }.to_vec())
}

fn font(dpi: u32, bold: bool) -> HFONT {
    let mut all = NONCLIENTMETRICSW {
        cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
        ..Default::default()
    };
    let to = Some((&raw mut all).cast());
    // SAFETY: the structure says its length and outlives the calls.
    unsafe {
        let _ = SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS.0, all.cbSize, to, 0, dpi);
        if bold {
            all.lfMenuFont.lfWeight = 700;
        }
        CreateFontIndirectW(&all.lfMenuFont)
    }
}

/// The first is what a press on the icon does.
fn is_bold(number: u32) -> bool {
    number == 1
}

/// SAFETY: `l` is what Windows gives with `WM_MEASUREITEM`: a [`MEASUREITEMSTRUCT`] that nothing else uses until this returns. Of
/// an item of a menu its `itemData` is 0 or what [`Items::get`] gave, and those items live.
pub unsafe fn measures(window: HWND, l: LPARAM) -> LRESULT {
    // SAFETY: as said above. The font is let go of before it is deleted, and the
    // surface given back.
    unsafe {
        let of = &mut *(l.0 as *mut MEASUREITEMSTRUCT);
        let Some(mut text) = (of.CtlType == ODT_MENU)
            .then(|| text_of(of.itemData))
            .flatten()
        else {
            return LRESULT(0);
        };
        let dpi = GetDpiForWindow(window).max(96);
        let surface = GetDC(Some(window));
        let font = font(dpi, is_bold(of.itemID));
        let before = SelectObject(surface, font.into());
        let mut room = RECT::default();
        DrawTextW(surface, &mut text, &mut room, DT_SINGLELINE | DT_CALCRECT);
        SelectObject(surface, before);
        let _ = DeleteObject(font.into());
        ReleaseDC(Some(window), surface);
        let room_beside = |at_96: u32| at_96 * dpi / 96;
        of.itemWidth = (room.right - room.left) as u32 + room_beside(36);
        of.itemHeight = (room.bottom - room.top) as u32 + room_beside(14);
    }
    LRESULT(1)
}

/// `window` is that of the menu's owner, by which it was measured, too.
///
/// SAFETY: `l` is what Windows gives with `WM_DRAWITEM`: a [`DRAWITEMSTRUCT`] that lives until this returns, and the rest as for
/// [`measures`].
pub unsafe fn draws(window: HWND, l: LPARAM) -> LRESULT {
    // SAFETY: as said above.
    unsafe {
        let of = &*(l.0 as *const DRAWITEMSTRUCT);
        let Some(mut text) = (of.CtlType == ODT_MENU)
            .then(|| text_of(of.itemData))
            .flatten()
        else {
            return LRESULT(0);
        };
        // All of it is to be as it was found.
        let before = SaveDC(of.hDC);
        if before == 0 {
            return LRESULT(0);
        }
        let is_chosen = of.itemState.0 & ODS_SELECTED.0 != 0;
        let brush = CreateSolidBrush(if is_chosen { CHOSEN } else { BEHIND });
        FillRect(of.hDC, &of.rcItem, brush);
        let _ = DeleteObject(brush.into());
        let dpi = GetDpiForWindow(window).max(96);
        let font = font(dpi, is_bold(of.itemID));
        SelectObject(of.hDC, font.into());
        SetBkMode(of.hDC, TRANSPARENT);
        SetTextColor(of.hDC, TEXT);
        let mut room = of.rcItem;
        room.left += (18 * dpi / 96) as i32;
        let how = DT_SINGLELINE | DT_VCENTER | DT_LEFT;
        DrawTextW(of.hDC, &mut text, &mut room, how);
        let _ = RestoreDC(of.hDC, before);
        let _ = DeleteObject(font.into());
    }
    LRESULT(1)
}

/// What is behind the items, until it is dropped.
pub struct Behind(HBRUSH);

pub fn darkens(menu: HMENU) -> Behind {
    // SAFETY: the brush lives until the menu is closed; the structure says its length.
    unsafe {
        let brush = CreateSolidBrush(BEHIND);
        let info = MENUINFO {
            cbSize: size_of::<MENUINFO>() as u32,
            fMask: MIM_BACKGROUND,
            hbrBack: brush,
            ..Default::default()
        };
        let _ = SetMenuInfo(menu, &info);
        Behind(brush)
    }
}

impl Drop for Behind {
    fn drop(&mut self) {
        // SAFETY: made above.
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: [i32; 5] = [16, 20, 24, 32, 48];

    fn all_of(face: Face, size: i32) -> Vec<(u8, u8)> {
        (0..size * size)
            .map(|n| covered(face, n % size, n / size, size))
            .collect()
    }

    #[test]
    fn each_has_a_sign_of_its_own() {
        for size in SIZES {
            for attention in [false, true] {
                let all = State::ALL.map(|state| all_of(Face { state, attention }, size));
                for (n, one) in all.iter().enumerate() {
                    let is_there = one.iter().filter(|a| a.0 > 127).count() as f32;
                    let share = is_there / one.len() as f32;
                    assert!((0.1..0.5).contains(&share), "{size} {n}: {share}");
                    for other in &all[..n] {
                        let differ = one.iter().zip(other);
                        let differ = differ.filter(|(a, b)| a.0.abs_diff(b.0) > 127).count();
                        // By shape alone, and by more than a few pixels.
                        assert!(differ * 12 > one.len(), "{size} {n}: {differ}");
                    }
                }
            }
        }
        let face = Face {
            state: State::Recording,
            attention: true,
        };
        assert!(Icon::now(face).is_some_and(|i| i.is_as_now(face)));
    }

    #[test]
    fn the_mark_stands_apart_from_the_sign_and_nothing_is_cut_off() {
        for (size, state) in SIZES.into_iter().flat_map(|s| State::ALL.map(|t| (s, t))) {
            let all = all_of(
                Face {
                    state,
                    attention: true,
                },
                size,
            );
            assert!(all.iter().all(|(sign, mark)| *sign == 0 || *mark == 0));
            assert!(all.iter().filter(|a| a.1 > 127).count() as i32 * 16 > size * size);
            let first = (0..size).flat_map(|n| [(n, 0), (0, n)]);
            for (x, y) in first {
                assert!(all[(y * size + x) as usize].0 < 60, "{size} {state:?}");
            }
            assert_eq!(
                all_of(
                    Face {
                        state,
                        attention: false
                    },
                    size
                )
                .iter()
                .map(|a| a.1)
                .max(),
                Some(0)
            );
        }
    }
}

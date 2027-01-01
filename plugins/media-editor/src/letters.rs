//! Words as outlines, by Windows, which takes what a font does not have from another one.

use tiny_skia::{Path, PathBuilder};
use windows::core::w;
use windows::Win32::Foundation::{POINT, SIZE};
use windows::Win32::Graphics::Gdi::*;

/// So many dots high are the letters Windows is asked for.
const EM: i32 = 1000;

/// One line of words, for letters that are one high.
#[derive(Clone, Debug, PartialEq)]
pub struct Letters {
    pub wide: f32,
    pub tall: f32,
    /// From the top left corner. None for a space.
    pub path: Option<Path>,
}

impl Letters {
    pub fn of(text: &str) -> Letters {
        let wide: Vec<u16> = text.encode_utf16().filter(|c| *c >= 32).collect();
        let (size, points, kinds) = outline(&wide).unwrap_or_default();
        Letters {
            wide: size.cx as f32 / EM as f32,
            tall: size.cy.max(EM) as f32 / EM as f32,
            path: path(&points, &kinds),
        }
    }
}

type Outline = (SIZE, Vec<POINT>, Vec<u8>);

fn outline(text: &[u16]) -> Option<Outline> {
    // SAFETY: the drawing place and the font are this function's, and are given back below in the order Windows asks for.
    // The two lists are as long as Windows was told.
    unsafe {
        let place = CreateCompatibleDC(None);
        if place.is_invalid() {
            return None;
        }
        let font = CreateFontW(
            -EM,
            0,
            0,
            0,
            FW_BOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_TT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            DEFAULT_QUALITY,
            (FF_DONTCARE.0 | DEFAULT_PITCH.0).into(),
            w!("Microsoft YaHei UI"),
        );
        let before = SelectObject(place, font.into());
        let _ = SetBkMode(place, TRANSPARENT);
        let mut size = SIZE::default();
        let drawn = GetTextExtentPoint32W(place, text, &mut size).as_bool()
            && BeginPath(place).as_bool()
            && TextOutW(place, 0, 0, text).as_bool()
            && EndPath(place).as_bool();
        let made = drawn.then(|| {
            let count = GetPath(place, None, None, 0).max(0);
            let mut points = vec![POINT::default(); count as usize];
            let mut kinds = vec![0u8; count as usize];
            if count > 0 {
                let (to, as_) = (points.as_mut_ptr(), kinds.as_mut_ptr());
                let got = GetPath(place, Some(to), Some(as_), count);
                points.truncate(got.max(0) as usize);
            }
            (size, points, kinds)
        });
        SelectObject(place, before);
        let _ = DeleteObject(font.into());
        let _ = DeleteDC(place);
        made
    }
}

fn path(points: &[POINT], kinds: &[u8]) -> Option<Path> {
    let at = |p: &POINT| (p.x as f32 / EM as f32, p.y as f32 / EM as f32);
    let mut path = PathBuilder::new();
    let mut n = 0;
    while let (Some(point), Some(kind)) = (points.get(n), kinds.get(n)) {
        let (x, y) = at(point);
        let mut last = *kind;
        match u32::from(kind & !(PT_CLOSEFIGURE as u8)) {
            k if k == PT_MOVETO => path.move_to(x, y),
            k if k == PT_BEZIERTO => {
                let (Some(b), Some(c)) = (points.get(n + 1), points.get(n + 2)) else {
                    break;
                };
                let (b, c) = (at(b), at(c));
                path.cubic_to(x, y, b.0, b.1, c.0, c.1);
                n += 2;
                last = kinds.get(n).copied().unwrap_or_default();
            }
            _ => path.line_to(x, y),
        }
        if u32::from(last) & PT_CLOSEFIGURE != 0 {
            path.close();
        }
        n += 1;
    }
    path.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_have_outlines_in_their_box() {
        for text in ["A", "价格 ¥1,280", "ភាសា", "🙂"] {
            let made = Letters::of(text);
            let bounds = made.path.expect(text).bounds();
            assert!(
                made.wide > 0.3 && made.tall >= 1.,
                "{text}: {made:?}",
                made = (made.wide, made.tall)
            );
            assert!(
                bounds.left() > -0.3 && bounds.right() < made.wide + 0.3,
                "{text}"
            );
            assert!(
                bounds.top() > -0.3 && bounds.bottom() < made.tall + 0.3,
                "{text}"
            );
        }
        assert!(Letters::of(" ").path.is_none());
        let (one, two) = (Letters::of("字").wide, Letters::of("字字").wide);
        assert!((two - 2. * one).abs() < 0.01);
    }
}

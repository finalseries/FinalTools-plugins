//! The few things that say which computer this is, as a picture for people: what the first page shows, and no more. It is
//! drawn from what is known and not taken from the window, where a notice or a name of the person's could be.
#![allow(unsafe_code)]

use std::io::Cursor;

use windows::core::{w, Error, Interface, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{E_FAIL, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows_numerics::Vector2;

use super::model::{Figure, Section};
use super::page::accent;
use super::sheets::{Home, Large, Wide};
use crate::theme::Palette;

/// In units of which there are [`SCALE`] pixels each.
const WIDE: f32 = 1000.;
const SCALE: f32 = 2.;
const MARGIN: f32 = 36.;
const GAP: f32 = 14.;
/// From the edge of a card to what is in it.
const PAD: f32 = 24.;
const CORNER: f32 = 20.;
const FOOT: f32 = 52.;

/// The sections that have something in the picture.
pub(super) const SHOWN: [Section; 8] = [
    Section::Processor,
    Section::Card,
    Section::Memory,
    Section::Storage,
    Section::Display,
    Section::Board,
    Section::Network,
    Section::System,
];

pub(super) struct Picture {
    pub home: Home,
    /// What is above it when the system is not to be told.
    pub other: String,
    /// The last line.
    pub foot: String,
    pub colors: Palette,
    pub wanted: [bool; Section::ALL.len()],
}

/// The context to draw in, and the picture in it. They go with it.
struct Bits {
    dc: HDC,
    bitmap: HBITMAP,
    at: *const u8,
    size: (i32, i32),
}

impl Bits {
    fn new(wide: i32, high: i32) -> Result<Bits> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: wide,
                // The first row is the one at the top.
                biHeight: -high,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut at = std::ptr::null_mut();
        // SAFETY: both are let go in `drop`, and `at` is only read while the bitmap is there.
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return Err(Error::from(E_FAIL));
            }
            let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut at, None, 0) {
                Ok(bitmap) => bitmap,
                Err(e) => {
                    let _ = DeleteDC(dc);
                    return Err(e);
                }
            };
            SelectObject(dc, bitmap.into());
            Ok(Bits {
                dc,
                bitmap,
                at: at.cast(),
                size: (wide, high),
            })
        }
    }

    fn png(&self) -> Result<Vec<u8>> {
        let (wide, high) = self.size;
        let long = wide as usize * high as usize * 4;
        // SAFETY: a bitmap of that size with four bytes for each, which is there as long as `self`, and all is drawn.
        let all = unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.at, long)
        };
        let all = all
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0]]);
        let picture = image::RgbImage::from_raw(wide as u32, high as u32, all.collect());
        let mut out = Cursor::new(Vec::new());
        let written = picture.map(|p| p.write_to(&mut out, image::ImageFormat::Png));
        match written {
            Some(Ok(())) => Ok(out.into_inner()),
            _ => Err(Error::from(E_FAIL)),
        }
    }
}

impl Drop for Bits {
    fn drop(&mut self) {
        // SAFETY: made by `new`, and nothing else has them.
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

/// How a text is drawn: its size, whether it is strong, and its colour.
#[derive(Clone, Copy)]
struct Look(f32, bool, u32);

struct Canvas<'a> {
    on: &'a ID2D1DCRenderTarget,
    writing: IDWriteFactory,
    others: Option<IDWriteFontFallback>,
}

fn colour(of: u32) -> D2D1_COLOR_F {
    let [_, r, g, b] = of.to_be_bytes().map(|c| f32::from(c) / 255.);
    D2D1_COLOR_F { r, g, b, a: 1. }
}

/// The fonts for what the first one does not have, in the order the window has them in.
fn fallback(writing: &IDWriteFactory) -> Result<IDWriteFontFallback> {
    let writing: IDWriteFactory2 = writing.cast()?;
    let names = [w!("Noto Sans SC"), w!("Microsoft YaHei UI")].map(|name| name.as_ptr());
    let wide = DWRITE_UNICODE_RANGE {
        first: 0x2e80,
        last: 0xffef,
    };
    // SAFETY: all of it outlives the calls.
    unsafe {
        let all = writing.CreateFontFallbackBuilder()?;
        all.AddMapping(&[wide], &names, None, PCWSTR::null(), PCWSTR::null(), 1.)?;
        all.AddMappings(&writing.GetSystemFontFallback()?)?;
        all.CreateFontFallback()
    }
}

impl Canvas<'_> {
    fn brush(&self, of: u32) -> Result<ID2D1SolidColorBrush> {
        // SAFETY: the colour outlives the call.
        unsafe { self.on.CreateSolidColorBrush(&colour(of), None) }
    }

    fn block(&self, [x, y, wide, high]: [f32; 4], round: f32, of: u32) -> Result<()> {
        let brush = self.brush(of)?;
        // SAFETY: as above.
        unsafe {
            self.on
                .FillRoundedRectangle(&rounded([x, y, wide, high], round), &brush)
        };
        Ok(())
    }

    fn card(&self, place: [f32; 4], colors: &Palette) -> Result<()> {
        self.block(place, CORNER, colors.card)?;
        if colors.contrast {
            let brush = self.brush(colors.edge)?;
            // SAFETY: as above.
            unsafe {
                self.on
                    .DrawRoundedRectangle(&rounded(place, CORNER), &brush, 1., None)
            };
        }
        Ok(())
    }

    fn laid(&self, text: &str, Look(size, is_strong, _): Look) -> Result<(IDWriteTextLayout, f32)> {
        let weight = match is_strong {
            true => DWRITE_FONT_WEIGHT_SEMI_BOLD,
            false => DWRITE_FONT_WEIGHT_NORMAL,
        };
        let family = match size >= 20. {
            true => w!("Segoe UI Variable Display"),
            false => w!("Segoe UI Variable Text"),
        };
        let text: Vec<u16> = HSTRING::from(text).to_vec();
        // SAFETY: the texts and places outlive the calls.
        unsafe {
            let (style, stretch) = (DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL);
            let writing = &self.writing;
            let format = writing.CreateTextFormat(
                family,
                None,
                weight,
                style,
                stretch,
                size,
                &HSTRING::from(lang::tag()),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            if let (Some(others), Ok(format)) = (&self.others, format.cast::<IDWriteTextFormat1>())
            {
                format.SetFontFallback(others)?;
            }
            let laid = writing.CreateTextLayout(&text, &format, WIDE, 100.)?;
            let mut is = DWRITE_TEXT_METRICS::default();
            laid.GetMetrics(&mut is)?;
            Ok((laid, is.widthIncludingTrailingWhitespace))
        }
    }

    /// Draws it from `x` on, standing on `y`. What is longer than `most` is drawn smaller, and is cut off when it would be
    /// too small. Says how wide it is.
    fn text(&self, text: &str, look: Look, x: f32, y: f32, most: f32) -> Result<f32> {
        if text.is_empty() {
            return Ok(0.);
        }
        let Look(size, is_strong, of) = look;
        let (mut laid, mut wide) = self.laid(text, look)?;
        if wide > most {
            let smaller = (size * most / wide).max(size * 0.7).floor();
            (laid, wide) = self.laid(text, Look(smaller, is_strong, of))?;
        }
        let brush = self.brush(of)?;
        // SAFETY: as above.
        unsafe {
            if wide > most {
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                };
                let dots = self.writing.CreateEllipsisTrimmingSign(&laid)?;
                laid.SetMaxWidth(most)?;
                laid.SetTrimming(&trimming, &dots)?;
                wide = most;
            }
            let mut lines = [DWRITE_LINE_METRICS::default()];
            laid.GetLineMetrics(Some(&mut lines), &mut 0)?;
            let from = Vector2 {
                x,
                y: y - lines[0].baseline,
            };
            self.on
                .DrawTextLayout(from, &laid, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
        Ok(wide)
    }

    /// The same, up to `x`.
    fn until(&self, text: &str, look: Look, x: f32, y: f32, most: f32) -> Result<()> {
        let (_, wide) = self.laid(text, look)?;
        let wide = wide.min(most);
        self.text(text, look, x - wide, y, most).map(|_| ())
    }

    fn wide(&self, of: Section, said: &Wide, at: [f32; 4], colors: &Palette) -> Result<()> {
        self.card(at, colors)?;
        let (x, y, room) = (at[0] + PAD, at[1], at[2] - 2. * PAD);
        let (plain, faint) = (colors.text, colors.faint);
        self.text(
            &of.name().text(),
            Look(14., true, accent(of, colors)),
            x,
            y + 37.,
            room,
        )?;
        self.text(&said.name, Look(27., true, plain), x, y + 71., room)?;
        self.text(&said.about, Look(15., false, faint), x, y + 95., room)?;
        let each = room / said.figures.len().max(1) as f32;
        for (n, figure) in said.figures.iter().enumerate() {
            let Figure {
                label,
                number,
                unit,
            } = figure;
            let (x, most) = (x + each * n as f32, each - 12.);
            let wide = self.text(number, Look(25., true, plain), x, y + 144., most)?;
            self.text(unit, Look(14., true, plain), x + wide + 5., y + 144., most)?;
            self.text(label, Look(13., false, faint), x, y + 164., most)?;
        }
        Ok(())
    }

    fn large(&self, of: Section, said: &Large, at: [f32; 4], colors: &Palette) -> Result<()> {
        self.card(at, colors)?;
        let (x, y, room) = (at[0] + PAD, at[1], at[2] - 2. * PAD);
        let (plain, faint) = (colors.text, colors.faint);
        self.text(
            &of.name().text(),
            Look(14., true, accent(of, colors)),
            x,
            y + 37.,
            room,
        )?;
        let wide = self.text(&said.number, Look(52., true, plain), x, y + 91., room)?;
        let gap = if said.number.is_empty() { 0. } else { 7. };
        let left = (room - wide - gap).max(1.);
        self.text(
            &said.unit,
            Look(23., true, faint),
            x + wide + gap,
            y + 91.,
            left,
        )?;
        self.text(&said.about, Look(15., false, faint), x, y + 116., room)?;
        let end = y + at[3] - PAD;
        for (n, (name, rest, share, is_low)) in said.bars.iter().rev().enumerate() {
            let top = end - 6. - 38. * n as f32;
            let (tint, beside) = match is_low {
                true => (colors.danger, colors.danger),
                false => (accent(of, colors), faint),
            };
            self.text(name, Look(13., true, plain), x, top - 9., room / 2.)?;
            self.until(
                rest,
                Look(13., *is_low, beside),
                x + room,
                top - 9.,
                room / 2.,
            )?;
            self.block([x, top, room, 6.], 3., colors.fill)?;
            let long = (room * share.clamp(0., 1.) as f32).max(6.);
            self.block([x, top, long, 6.], 3., tint)?;
        }
        for (n, (name, what)) in said.rows.iter().rev().enumerate() {
            let y = end - 3. - 33. * n as f32;
            self.block([x, y - 24., room, 1.], 0., colors.line)?;
            self.text(name, Look(14., false, faint), x, y, room / 2.)?;
            self.until(what, Look(14., true, plain), x + room, y, room / 2.)?;
        }
        Ok(())
    }
}

fn rounded([x, y, wide, high]: [f32; 4], round: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: x,
            top: y,
            right: x + wide,
            bottom: y + high,
        },
        radiusX: round,
        radiusY: round,
    }
}

impl Picture {
    // Not in line: with this loop in `png` six times over, rustc 1.100 never came to the end of the release build
    // (`lto = true`, one codegen unit), which only tools/pack.sh makes.
    #[inline(never)]
    fn has(&self, of: Section) -> bool {
        let all = Section::ALL.iter().zip(&self.wanted);
        all.into_iter().any(|(s, is)| *s == of && *is)
    }

    /// As a PNG file. Not on the thread of the window: it takes a moment.
    pub fn png(&self) -> Result<Vec<u8>> {
        let home = &self.home;
        let wide = [
            (Section::Processor, &home.processor),
            (Section::Card, &home.card),
        ];
        let large = [
            (Section::Memory, &home.memory),
            (Section::Storage, &home.storage),
            (Section::Display, &home.display),
        ];
        let wide: Vec<_> = wide.into_iter().filter(|(of, _)| self.has(*of)).collect();
        let large: Vec<_> = large.into_iter().filter(|(of, _)| self.has(*of)).collect();
        let others: Vec<_> = home
            .others
            .iter()
            .filter(|(of, ..)| self.has(*of))
            .collect();
        let head = if self.has(Section::System) {
            124.
        } else {
            100.
        };
        // Of each row how high it is and how many there are in it.
        let rows = [(188., wide.len()), (226., large.len()), (96., others.len())];
        let there = || rows.iter().filter(|(_, count)| *count > 0);
        let high = there().map(|(high, _)| high + GAP).sum::<f32>() + head + FOOT - GAP;

        let pixels = |of: f32| (of * SCALE).round() as i32;
        let bits = Bits::new(pixels(WIDE), pixels(high))?;
        // SAFETY: plain calls of Direct2D and DirectWrite; what they are given outlives them.
        unsafe {
            let drawing: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let on = drawing.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96. * SCALE,
                dpiY: 96. * SCALE,
                ..Default::default()
            })?;
            let all = RECT {
                right: bits.size.0,
                bottom: bits.size.1,
                ..Default::default()
            };
            on.BindDC(bits.dc, &all)?;
            on.BeginDraw();
            on.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            on.Clear(Some(&colour(self.colors.paper)));
            let writing: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let canvas = Canvas {
                on: &on,
                // Without them Windows chooses one itself.
                others: fallback(&writing).ok(),
                writing,
            };
            let drawn = self.draw(&canvas, head, high, (&wide, &large, &others));
            on.EndDraw(None, None)?;
            drawn?;
        }
        bits.png()
    }

    #[allow(clippy::type_complexity)]
    fn draw(
        &self,
        on: &Canvas<'_>,
        head: f32,
        high: f32,
        (wide, large, others): (
            &[(Section, &Wide)],
            &[(Section, &Large)],
            &[&super::sheets::Other],
        ),
    ) -> Result<()> {
        let (colors, room) = (&self.colors, WIDE - 2. * MARGIN);
        let (plain, faint) = (colors.text, colors.faint);
        let inside = MARGIN + 4.;
        let title: &str = match self.has(Section::System) {
            true => {
                let about = Look(16., false, faint);
                on.text(&self.home.subtitle, about, inside, 100., room)?;
                &self.home.title
            }
            false => &self.other,
        };
        on.text(title, Look(38., true, plain), inside, 72., room)?;
        let place = |n: usize, count: usize, y: f32, high: f32| {
            let each = (room - GAP * (count - 1) as f32) / count as f32;
            [MARGIN + (each + GAP) * n as f32, y, each, high]
        };
        let mut y = head;
        for (n, (of, said)) in wide.iter().enumerate() {
            on.wide(*of, said, place(n, wide.len(), y, 188.), colors)?;
        }
        if !wide.is_empty() {
            y += 188. + GAP;
        }
        for (n, (of, said)) in large.iter().enumerate() {
            on.large(*of, said, place(n, large.len(), y, 226.), colors)?;
        }
        if !large.is_empty() {
            y += 226. + GAP;
        }
        if !others.is_empty() {
            on.card([MARGIN, y, room, 96.], colors)?;
            let each = (room - 2. * PAD) / others.len() as f32;
            for (n, (_, name, what, about)) in others.iter().enumerate() {
                let (x, most) = (MARGIN + PAD + each * n as f32, each - 14.);
                on.text(name, Look(13., false, faint), x, y + 32., most)?;
                on.text(what, Look(16., true, plain), x, y + 55., most)?;
                on.text(about, Look(13., false, faint), x, y + 76., most)?;
            }
        }
        let foot = Look(12.5, false, faint);
        on.text(&self.foot, foot, inside, high - 21., room)?;
        Ok(())
    }
}

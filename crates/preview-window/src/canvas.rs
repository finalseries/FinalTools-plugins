//! Where the content is drawn: Direct2D and DirectWrite on a device of Windows' own that needs no graphics card. That one is
//! there in a fifth of the time the card's driver takes, and with a quarter of its memory. A format that moves may want the
//! other; only this file would know.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use windows::core::{w, Interface, Result, PCWSTR};
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

use safe_read::facts::Picture;

use crate::body::Area;
use crate::look::{Color, Look};
use crate::prose::Script;

/// What all windows share.
pub(crate) struct Tools {
    factory: IDXGIFactory2,
    device: ID3D11Device,
    drawing: ID2D1Device,
    title: IDWriteTextFormat,
    plain: IDWriteTextFormat,
    signs: IDWriteTextFormat,
    pub writing: IDWriteFactory,
    /// For [`crate::code`], in the size it was asked for last.
    pub code: RefCell<Option<(f32, IDWriteTextFormat)>>,
    /// For [`crate::prose`], in the sizes it was asked for last.
    pub prose: RefCell<Vec<((Script, f32), IDWriteTextFormat)>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Title,
    Plain,
    Quiet,
}

impl Tools {
    pub fn new() -> Result<Rc<Tools>> {
        // SAFETY: what is made is owned here; the one place written to outlives the call.
        unsafe {
            let mut device = None;
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT
                | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                flags,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )?;
            let device: ID3D11Device = device.ok_or(windows::core::Error::empty())?;
            let adapter = device.cast::<IDXGIDevice>()?;
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let writing: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let format = |family, size, weight| -> Result<IDWriteTextFormat> {
                let format = writing.CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("zh-CN"),
                )?;
                format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                // A name may be long and without a space.
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
                Ok(format)
            };
            Ok(Rc::new(Tools {
                factory: adapter.GetAdapter()?.GetParent()?,
                drawing: factory.CreateDevice(&adapter)?,
                title: format(w!("Segoe UI"), 18.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                plain: format(w!("Segoe UI"), 14.0, DWRITE_FONT_WEIGHT_NORMAL)?,
                signs: format(signs(&writing)?, 16.0, DWRITE_FONT_WEIGHT_NORMAL)?,
                writing,
                code: RefCell::default(),
                prose: RefCell::default(),
                device,
            }))
        }
    }
}

/// Windows 10 has the older of the two only.
fn signs(writing: &IDWriteFactory) -> Result<PCWSTR> {
    let (mut all, mut at, mut has) = (None, 0, windows::core::BOOL::default());
    let new = w!("Segoe Fluent Icons");
    // SAFETY: only asks, and writes to what outlives the calls.
    unsafe {
        writing.GetSystemFontCollection(&mut all, false)?;
        if let Some(all) = all {
            all.FindFamilyName(new, &mut at, &mut has)?;
        }
    }
    Ok(if has.as_bool() {
        new
    } else {
        w!("Segoe MDL2 Assets")
    })
}

pub(crate) struct Canvas {
    tools: Rc<Tools>,
    context: ID2D1DeviceContext,
    chain: IDXGISwapChain1,
    size: (u32, u32),
    dpi: f32,
}

const FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;

impl Canvas {
    /// For another one on the same device.
    pub fn tools(&self) -> Rc<Tools> {
        self.tools.clone()
    }

    pub fn new(tools: Rc<Tools>, window: HWND) -> Result<Canvas> {
        // SAFETY: the window is one of this thread's, and the structures outlive the calls.
        unsafe {
            let context = tools
                .drawing
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let how = DXGI_SWAP_CHAIN_DESC1 {
                Width: 1,
                Height: 1,
                Format: FORMAT,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_NONE,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                ..DXGI_SWAP_CHAIN_DESC1::default()
            };
            let chain =
                tools
                    .factory
                    .CreateSwapChainForHwnd(&tools.device, window, &how, None, None)?;
            // Alt+Enter is for nobody here.
            let _ = tools
                .factory
                .MakeWindowAssociation(window, DXGI_MWA_NO_WINDOW_CHANGES);
            Ok(Canvas {
                tools,
                context,
                chain,
                size: (0, 0),
                dpi: 0.0,
            })
        }
    }

    /// Draws the whole of it. An error means that there has to be another one.
    pub fn draw(
        &mut self,
        size: (u32, u32),
        dpi: u32,
        look: &Look,
        how: impl FnOnce(&Painter, Area),
    ) -> Result<()> {
        let size = (size.0.max(1), size.1.max(1));
        // SAFETY: as in `new`; the buffer is let go of before its size changes, and `EndDraw` follows `BeginDraw`.
        unsafe {
            if (size, dpi as f32) != (self.size, self.dpi) {
                self.context.SetTarget(None);
                let same = DXGI_SWAP_CHAIN_FLAG(0);
                self.chain
                    .ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_UNKNOWN, same)?;
                let buffer: IDXGISurface = self.chain.GetBuffer(0)?;
                let how = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: FORMAT,
                        alphaMode: D2D1_ALPHA_MODE_IGNORE,
                    },
                    dpiX: dpi as f32,
                    dpiY: dpi as f32,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    ..D2D1_BITMAP_PROPERTIES1::default()
                };
                let target = self
                    .context
                    .CreateBitmapFromDxgiSurface(&buffer, Some(&how))?;
                self.context.SetTarget(&target);
                self.context.SetDpi(dpi as f32, dpi as f32);
                (self.size, self.dpi) = (size, dpi as f32);
            }
            let unit = 96.0 / dpi as f32;
            let area = Area {
                x: 0.0,
                y: 0.0,
                w: size.0 as f32 * unit,
                h: size.1 as f32 * unit,
            };
            self.context.BeginDraw();
            self.context.Clear(Some(&color(look.back)));
            how(&self.painter(look), area);
            self.context.EndDraw(None, None)?;
            self.chain.Present(0, DXGI_PRESENT(0)).ok()
        }
    }

    pub fn painter<'a>(&'a self, look: &'a Look) -> Painter<'a> {
        Painter {
            canvas: self,
            look,
            brushes: RefCell::default(),
        }
    }
}

/// Draws in units, and in the colours of the window.
pub struct Painter<'a> {
    canvas: &'a Canvas,
    pub look: &'a Look,
    brushes: RefCell<Vec<(Color, ID2D1SolidColorBrush)>>,
}

impl Painter<'_> {
    pub(crate) fn tools(&self) -> &Tools {
        &self.canvas.tools
    }

    pub(crate) fn context(&self) -> &ID2D1DeviceContext {
        &self.canvas.context
    }

    /// One for each colour as long as this is there, for what has many of the same.
    pub(crate) fn brush(&self, with: Color) -> Option<ID2D1SolidColorBrush> {
        let mut brushes = self.brushes.borrow_mut();
        if let Some((_, brush)) = brushes.iter().find(|(of, _)| *of == with) {
            return Some(brush.clone());
        }
        // SAFETY: only makes one.
        let brush = unsafe { self.context().CreateSolidColorBrush(&color(with), None) }.ok()?;
        brushes.push((with, brush.clone()));
        Some(brush)
    }

    pub fn fill(&self, area: Area, with: Color) {
        // SAFETY: between `BeginDraw` and `EndDraw`, which says what went wrong.
        unsafe {
            if let Some(brush) = self.brush(with) {
                self.context().FillRectangle(&rect(area), &brush);
            }
        }
    }

    /// Its middle in the middle, in as many lines as it takes.
    pub fn text(&self, text: &str, style: Style, area: Area) {
        self.write(text, style, area, DWRITE_TEXT_ALIGNMENT_CENTER);
    }

    /// The same from the left edge on.
    pub fn left(&self, text: &str, style: Style, area: Area) {
        self.write(text, style, area, DWRITE_TEXT_ALIGNMENT_LEADING);
    }

    /// One row of text in the middle of its height, from the left edge on or up to the right one. What there is no room for is
    /// not seen.
    pub fn row(&self, text: &str, with: Color, area: Area, right: bool) {
        let aligned = if right {
            DWRITE_TEXT_ALIGNMENT_TRAILING
        } else {
            DWRITE_TEXT_ALIGNMENT_LEADING
        };
        self.one(text, &self.canvas.tools.plain, with, area, aligned);
    }

    /// The same from the left edge on, where what there is no room for has `…` in its place. Whether there is any such.
    pub fn short(&self, text: &str, with: Color, area: Area) -> bool {
        let tools = &self.canvas.tools;
        let Some(brush) = self.brush(with).filter(|_| area.w > 0.0) else {
            return !text.is_empty();
        };
        let how = || -> Result<bool> {
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..DWRITE_TRIMMING::default()
            };
            let mut metrics = DWRITE_TEXT_METRICS::default();
            // SAFETY: as in `write`; the text outlives the call that copies it, and what is written to outlives its call.
            unsafe {
                // A text may be long, and few letters are that narrow. Of those that are, more is needed.
                let mut most = (area.w * 2.0) as usize + 1;
                let layout = loop {
                    let end = text.char_indices().nth(most).map(|(at, _)| at);
                    let some = &text[..end.unwrap_or(text.len())];
                    let units: Vec<u16> = some.encode_utf16().collect();
                    let layout =
                        tools
                            .writing
                            .CreateTextLayout(&units, &tools.plain, area.w, area.h)?;
                    layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                    layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
                    layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                    layout.GetMetrics(&mut metrics)?;
                    if metrics.width > area.w || end.is_none() {
                        break layout;
                    }
                    most = most.saturating_mul(4);
                };
                let is_short = metrics.width > area.w;
                if is_short {
                    let sign = tools.writing.CreateEllipsisTrimmingSign(&tools.plain)?;
                    layout.SetTrimming(&trimming, &sign)?;
                }
                let at = windows_numerics::Vector2 {
                    x: area.x,
                    y: area.y,
                };
                let how = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT | D2D1_DRAW_TEXT_OPTIONS_CLIP;
                self.context().DrawTextLayout(at, &layout, &brush, how);
                Ok(is_short)
            }
        };
        how().unwrap_or(true)
    }

    /// One of the signs Windows has, in the middle.
    pub fn sign(&self, sign: &str, with: Color, area: Area) {
        let format = &self.canvas.tools.signs;
        self.one(sign, format, with, area, DWRITE_TEXT_ALIGNMENT_CENTER);
    }

    /// The same as high as the area, for what has nothing else to be seen of it.
    pub fn large_sign(&self, sign: &str, with: Color, area: Area) {
        let writing = &self.canvas.tools.writing;
        // SAFETY: only makes one, with names that are there as long as the process.
        let format = signs(writing).and_then(|family| unsafe {
            writing.CreateTextFormat(
                family,
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                area.h.max(1.0),
                w!("zh-CN"),
            )
        });
        if let Ok(format) = format {
            self.one(sign, &format, with, area, DWRITE_TEXT_ALIGNMENT_CENTER);
        }
    }

    fn one(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        with: Color,
        area: Area,
        aligned: DWRITE_TEXT_ALIGNMENT,
    ) {
        let text: Vec<u16> = text.encode_utf16().collect();
        let (Some(brush), true) = (self.brush(with), area.w > 0.0) else {
            return;
        };
        // SAFETY: as in `write`; the text outlives the call that copies it.
        unsafe {
            let writing = &self.canvas.tools.writing;
            let Ok(layout) = writing.CreateTextLayout(&text, format, area.w, area.h) else {
                return;
            };
            let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let _ = layout.SetTextAlignment(aligned);
            let _ = layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let at = windows_numerics::Vector2 {
                x: area.x,
                y: area.y,
            };
            let how = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT | D2D1_DRAW_TEXT_OPTIONS_CLIP;
            self.context().DrawTextLayout(at, &layout, &brush, how);
        }
    }

    /// How wide a [`Painter::row`] of this is.
    pub fn width(&self, text: &str) -> f32 {
        const ANY: f32 = 1e6;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        let measured = self.layout(text, Style::Plain, ANY).map(|layout| {
            // SAFETY: only asks, and writes to a structure that outlives the call.
            unsafe { layout.GetMetrics(&mut metrics) }
        });
        measured.map_or(0.0, |_| metrics.widthIncludingTrailingWhitespace.ceil())
    }

    /// Nothing that `how` draws is seen outside of the area.
    pub fn within(&self, area: Area, how: impl FnOnce()) {
        // SAFETY: as in `fill`; each of these calls has the other.
        unsafe {
            self.context()
                .PushAxisAlignedClip(&rect(area), D2D1_ANTIALIAS_MODE_ALIASED)
        };
        how();
        // SAFETY: as above.
        unsafe { self.context().PopAxisAlignedClip() };
    }

    /// So much of it is full, from 0 to 1. Its frame is as easy to see as what is written.
    pub fn bar(&self, area: Area, full: f32) {
        let line = 1.0;
        let inside = Area {
            x: area.x + line,
            y: area.y + line,
            w: (area.w - 2.0 * line).max(0.0),
            h: (area.h - 2.0 * line).max(0.0),
        };
        self.fill(area, self.look.quiet);
        self.fill(inside, self.look.back);
        let w = inside.w * full.clamp(0.0, 1.0);
        self.fill(Area { w, ..inside }, self.look.on);
    }

    /// How many dots of the screen a unit is.
    pub fn scale(&self) -> f32 {
        self.canvas.dpi / 96.0
    }

    /// Dots for those of the screen, one for one, from there on: four bytes each, blue first, and nothing is seen through
    /// them. They are not kept.
    pub fn dots(&self, at: (i32, i32), width: u32, dots: &[u8]) {
        let height = (dots.len() / 4).checked_div(width as usize).unwrap_or(0) as u32;
        assert_eq!(dots.len(), width as usize * height as usize * 4);
        if dots.is_empty() {
            return;
        }
        let size = D2D_SIZE_U { width, height };
        let how = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: FORMAT,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let (x, y) = (at.0 as f32, at.1 as f32);
        let at = D2D_RECT_F {
            left: x,
            top: y,
            right: x + width as f32,
            bottom: y + height as f32,
        };
        // SAFETY: as in `fill`; there are as many as was seen above.
        unsafe {
            let context = &self.canvas.context;
            let target: &ID2D1RenderTarget = context;
            let from = Some(dots.as_ptr().cast());
            if let Ok(bitmap) = target.CreateBitmap(size, from, width * 4, &how) {
                context.SetUnitMode(D2D1_UNIT_MODE_PIXELS);
                let exact = D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR;
                context.DrawBitmap(&bitmap, Some(&at), 1.0, exact, None, None);
                context.SetUnitMode(D2D1_UNIT_MODE_DIPS);
                // Otherwise all of a window's would be there at once until the end.
                let _ = context.Flush(None, None);
            }
        }
    }

    /// The same for a part of a picture that is `width` dots wide, as large as `size`: `columns` and `rows` of it are seen,
    /// and nothing else of it is looked at.
    pub fn part(
        &self,
        at: (i32, i32),
        size: (u32, u32),
        width: u32,
        (columns, rows): (Range<u32>, Range<u32>),
        dots: &[u8],
    ) {
        let row = width as usize * 4;
        assert!(columns.end <= width && dots.len() >= rows.end as usize * row);
        if columns.is_empty() || rows.is_empty() {
            return;
        }
        let own = D2D_SIZE_U {
            width: columns.end - columns.start,
            height: rows.end - rows.start,
        };
        let how = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: FORMAT,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let from = &dots[rows.start as usize * row + columns.start as usize * 4..];
        let (x, y) = (at.0 as f32, at.1 as f32);
        let to = D2D_RECT_F {
            left: x,
            top: y,
            right: x + size.0 as f32,
            bottom: y + size.1 as f32,
        };
        let how_drawn = if size == (own.width, own.height) {
            D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR
        } else {
            D2D1_INTERPOLATION_MODE_LINEAR
        };
        // SAFETY: as in `fill`; the last row that is read ends where the last dot of it does, which was seen above.
        unsafe {
            let context = &self.canvas.context;
            let target: &ID2D1RenderTarget = context;
            let from = Some(from.as_ptr().cast());
            if let Ok(bitmap) = target.CreateBitmap(own, from, row as u32, &how) {
                context.SetUnitMode(D2D1_UNIT_MODE_PIXELS);
                context.DrawBitmap(&bitmap, Some(&to), 1.0, how_drawn, None, None);
                context.SetUnitMode(D2D1_UNIT_MODE_DIPS);
                // Otherwise all of a window's would be there at once until the end.
                let _ = context.Flush(None, None);
            }
        }
    }

    pub(crate) fn picture(&self, picture: &Picture, area: Area) {
        let size = D2D_SIZE_U {
            width: picture.side,
            height: picture.side,
        };
        let how = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: FORMAT,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        // SAFETY: as in `fill`; a `Picture` has four bytes for each of its dots.
        unsafe {
            let context = &self.canvas.context;
            let dots = Some(picture.dots.as_ptr().cast());
            // The two contexts have a call of this name each.
            let target: &ID2D1RenderTarget = context;
            if let Ok(bitmap) = target.CreateBitmap(size, dots, picture.side * 4, &how) {
                let soft = D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC;
                let at = rect(area);
                context.DrawBitmap(&bitmap, Some(&at), 1.0, soft, None, None);
            }
        }
    }

    fn write(&self, text: &str, style: Style, area: Area, aligned: DWRITE_TEXT_ALIGNMENT) {
        let with = match style {
            Style::Quiet => self.look.quiet,
            _ => self.look.text,
        };
        let Some(layout) = self.layout(text, style, area.w) else {
            return;
        };
        // SAFETY: as in `fill`.
        unsafe {
            let context = &self.canvas.context;
            let _ = layout.SetTextAlignment(aligned);
            if let Ok(brush) = context.CreateSolidColorBrush(&color(with), None) {
                let at = windows_numerics::Vector2 {
                    x: area.x,
                    y: area.y,
                };
                let how = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
                context.DrawTextLayout(at, &layout, &brush, how);
            }
        }
    }

    /// How high the text is when it is so wide.
    pub fn height(&self, text: &str, style: Style, width: f32) -> f32 {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        let measured = self.layout(text, style, width).map(|layout| {
            // SAFETY: only asks, and writes to a structure that outlives the call.
            unsafe { layout.GetMetrics(&mut metrics) }
        });
        measured.map_or(0.0, |_| metrics.height.ceil())
    }

    fn layout(&self, text: &str, style: Style, width: f32) -> Option<IDWriteTextLayout> {
        let tools = &self.canvas.tools;
        let format = match style {
            Style::Title => &tools.title,
            _ => &tools.plain,
        };
        let text: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: the text outlives the call, which copies it.
        unsafe {
            tools
                .writing
                .CreateTextLayout(&text, format, width.max(1.0), f32::MAX)
        }
        .ok()
    }
}

pub(crate) fn color(Color(r, g, b): Color) -> D2D1_COLOR_F {
    let part = |c: u8| f32::from(c) / 255.0;
    D2D1_COLOR_F {
        r: part(r),
        g: part(g),
        b: part(b),
        a: 1.0,
    }
}

pub(crate) fn rect(area: Area) -> D2D_RECT_F {
    D2D_RECT_F {
        left: area.x,
        top: area.y,
        right: area.x + area.w,
        bottom: area.y + area.h,
    }
}

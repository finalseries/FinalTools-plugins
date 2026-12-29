//! Text whose characters are as wide as each other, as code is written: measured character by character for a body that lays
//! out its lines itself, or laid out by Windows where it goes from the right to the left.

use std::cell::RefCell;
use std::mem::ManuallyDrop;
use std::ops::Range;
use std::rc::Rc;

use windows::core::{w, Interface, Result, BOOL};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;

use crate::body::Area;
use crate::canvas::{color, rect, Painter};
use crate::look::Color;

/// A text and how it is to be laid out. Nothing in it may end a line.
#[derive(Clone, Copy, Debug)]
pub struct Code<'a> {
    pub text: &'a str,
    /// Of the letters, in units.
    pub size: f32,
    /// From one row to the next, in units.
    pub high: f32,
    /// How wide a row may be before the next one begins. If it does not wrap there is only one, and it gets at least that.
    pub room: f32,
    pub wraps: bool,
    /// From where a tab may end to the next such place.
    pub tab: f32,
    /// It begins at the right.
    pub from_right: bool,
}

/// Something Windows draws as one: mostly a character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cluster {
    /// In bytes of the text.
    pub long: usize,
    pub wide: f32,
    /// A row may end behind it.
    pub breaks: bool,
    pub blank: bool,
}

/// Where one of several parts of a text is, or some of it: in what goes both ways a part may be in several places.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    /// The number of the part.
    pub part: usize,
    pub area: Area,
}

/// How Windows laid out a [`Code`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rows {
    /// How many bytes of the text are in each.
    pub long: Vec<usize>,
    /// Of the widest.
    pub wide: f32,
    /// To draw it with.
    pub laid: Option<Laid>,
}

/// It is kept for the next time: to lay out a long line takes a while.
#[derive(Clone, Debug)]
pub struct Laid {
    layout: IDWriteTextLayout,
    /// How far to the right of where Windows has it: to tell it of more room would have it lay out all of it anew.
    aside: f32,
    inks: Rc<RefCell<Inks>>,
}

impl PartialEq for Laid {
    fn eq(&self, other: &Laid) -> bool {
        self.layout == other.layout
    }
}

impl From<IDWriteTextLayout> for Laid {
    fn from(layout: IDWriteTextLayout) -> Laid {
        Laid {
            layout,
            aside: 0.0,
            inks: Rc::default(),
        }
    }
}

/// What it was drawn with last. Windows lays out all of a line anew when a part of it gets another brush, but not when a brush
/// gets another colour.
#[derive(Debug, Default)]
struct Inks {
    of: Option<ID2D1DeviceContext>,
    colours: Vec<(Range<usize>, Color)>,
    brushes: Vec<(Color, ID2D1SolidColorBrush)>,
}

impl Laid {
    /// The place in `text`, which it was made of, that is nearest to that point, or where what is under it begins. The point is
    /// from where it is drawn from.
    pub fn at(&self, text: &str, (x, y): (f32, f32), under: bool) -> usize {
        let (mut behind, mut inside) = (BOOL(0), BOOL(0));
        let mut hit = DWRITE_HIT_TEST_METRICS::default();
        // SAFETY: what it writes to outlives the call.
        let found = unsafe {
            self.layout
                .HitTestPoint(x - self.aside, y, &mut behind, &mut inside, &mut hit)
        };
        if found.is_err() {
            return 0;
        }
        let units = hit.textPosition
            + if behind.as_bool() && !under {
                hit.length
            } else {
                0
            };
        Units::new(text).take(units as usize)
    }

    /// Where what comes at that place begins.
    pub fn place(&self, text: &str, at: usize) -> (f32, f32) {
        let (mut x, mut y) = (0.0, 0.0);
        let mut hit = DWRITE_HIT_TEST_METRICS::default();
        let units = Units::new(text).upto(at) as u32;
        // SAFETY: as in `at`.
        let _ = unsafe {
            self.layout
                .HitTestTextPosition(units, false, &mut x, &mut y, &mut hit)
        };
        (x + self.aside, y)
    }

    /// Where each of these is, which come one after another.
    pub fn areas(&self, text: &str, parts: &[Range<usize>]) -> Vec<Piece> {
        let mut units = Units::new(text);
        let mut all = Vec::new();
        let mut hits = vec![DWRITE_HIT_TEST_METRICS::default(); 8];
        for (part, range) in parts.iter().enumerate() {
            let start = units.upto(range.start);
            let long = (units.upto(range.end) - start) as u32;
            let mut count = 0;
            let mut find = |hits: &mut [_]| {
                let to = Some(hits);
                // SAFETY: as in `at`; it is told how many there is room for, and says how many there are.
                let how = unsafe {
                    self.layout
                        .HitTestTextRange(start as u32, long, 0.0, 0.0, to, &mut count)
                };
                (how.is_ok(), count as usize)
            };
            let (mut is_found, there_are) = find(&mut hits);
            if !is_found && there_are > hits.len() {
                hits.resize(there_are, DWRITE_HIT_TEST_METRICS::default());
                (is_found, _) = find(&mut hits);
            }
            if !is_found {
                continue;
            }
            all.extend(hits.iter().take(count as usize).map(|hit| Piece {
                part,
                area: Area {
                    x: hit.left + self.aside,
                    y: hit.top,
                    w: hit.width,
                    h: hit.height,
                },
            }));
        }
        all
    }
}

const FONT: windows::core::PCWSTR = w!("Consolas");
/// Where the letters stand in a row, of its height.
const BASE: f32 = 0.76;

impl Painter<'_> {
    /// Each one of the text in turn, as if it were a single row.
    pub fn clusters(&self, code: &Code) -> Vec<Cluster> {
        let mut long = Units::new(code.text);
        let mut clusters = Vec::new();
        let measured = self.written(code).and_then(|layout| {
            // There are never more than units, and no text without any is asked for.
            let mut all = vec![DWRITE_CLUSTER_METRICS::default(); code.text.len()];
            let mut count = 0;
            // SAFETY: it is given room for so many, and says how many there are.
            unsafe { layout.GetClusterMetrics(Some(&mut all), &mut count) }?;
            all.truncate(count as usize);
            Ok(all)
        });
        for one in measured.unwrap_or_default() {
            clusters.push(Cluster {
                long: long.take(one.length.into()),
                wide: one.width,
                breaks: one._bitfield & 1 != 0,
                blank: one._bitfield & 2 != 0,
            });
        }
        clusters
    }

    /// Has Windows lay it out, and says where the rows end.
    pub fn lay(&self, code: &Code) -> Rows {
        let laid = self.written(code).and_then(|layout| {
            let mut about = DWRITE_TEXT_METRICS::default();
            // SAFETY: as in `clusters`; `about` outlives the call.
            unsafe {
                layout.GetMetrics(&mut about)?;
                let (mut wide, mut aside) = (about.width, 0.0);
                if !code.wraps {
                    wide = about.widthIncludingTrailingWhitespace.ceil();
                    if code.from_right {
                        // There it had no room, and began at the right of that.
                        aside = code.room.max(wide);
                    }
                }
                let mut count = about.lineCount;
                let mut all = vec![DWRITE_LINE_METRICS::default(); count as usize];
                layout.GetLineMetrics(Some(&mut all), &mut count)?;
                let mut long = Units::new(code.text);
                let long = all.iter().map(|row| long.take(row.length as usize));
                Ok(Rows {
                    long: long.collect(),
                    wide,
                    laid: Some(Laid {
                        aside,
                        ..layout.clone().into()
                    }),
                })
            }
        });
        laid.unwrap_or_default()
    }

    /// Draws it from there on, each of the ranges (in bytes) in its colour, and what is in none in that of the text.
    pub fn code(&self, code: &Code, at: (f32, f32), colours: &[(Range<usize>, Color)]) {
        if let Ok(layout) = self.written(code) {
            self.laid(&layout.into(), code.text, at, colours, &[], |_| {});
        }
    }

    /// The same of what is laid out already, which was `text`. In each of the areas of `over` all of the letters are in that one
    /// colour, over what `behind` draws there, which is told the number of it.
    pub fn laid(
        &self,
        laid: &Laid,
        text: &str,
        at: (f32, f32),
        colours: &[(Range<usize>, Color)],
        over: &[(Area, Color)],
        behind: impl Fn(usize),
    ) {
        let Some(plain) = self.brush(self.look.text) else {
            return;
        };
        let mut inks = laid.inks.borrow_mut();
        let is_same = inks.colours == colours
            && (colours.is_empty() || inks.of.as_ref() == Some(self.context()));
        if !is_same {
            *inks = self.inks(&laid.layout, text, colours);
        }
        let at = windows_numerics::Vector2 {
            x: at.0 + laid.aside,
            y: at.1,
        };
        let draw = |with: &ID2D1SolidColorBrush| {
            let how = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
            // SAFETY: between `BeginDraw` and `EndDraw`, which says what went wrong.
            unsafe {
                self.context().DrawTextLayout(at, &laid.layout, with, how);
            }
        };
        draw(&plain);
        if over.is_empty() {
            return;
        }
        (0..over.len()).for_each(behind);
        // All of it is drawn each time, so what has the same colour is drawn at once.
        let mut done = Vec::new();
        for (_, with) in over {
            if done.contains(with) {
                continue;
            }
            done.push(*with);
            let same = over.iter().filter(|(_, colour)| colour == with);
            let areas: Vec<_> = same.map(|(area, _)| *area).collect();
            let (Some(brush), Ok(mask)) = (self.brush(*with), self.mask(&areas)) else {
                continue;
            };
            let mut how = D2D1_LAYER_PARAMETERS1 {
                contentBounds: D2D_RECT_F {
                    left: f32::MIN,
                    top: f32::MIN,
                    right: f32::MAX,
                    bottom: f32::MAX,
                },
                geometricMask: ManuallyDrop::new(Some(mask)),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_ALIASED,
                maskTransform: windows_numerics::Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            // SAFETY: the same; what is pushed is popped, and the mask is let go of once.
            unsafe {
                self.context().PushLayer(&how, None);
                for (_, ink) in &inks.brushes {
                    ink.SetColor(&color(*with));
                }
                draw(&brush);
                self.context().PopLayer();
                ManuallyDrop::drop(&mut how.geometricMask);
            }
        }
        for (was, ink) in &inks.brushes {
            // SAFETY: only changes the brush, which is this layout's.
            unsafe { ink.SetColor(&color(*was)) };
        }
    }

    /// Whatever is in one of these.
    fn mask(&self, areas: &[Area]) -> Result<ID2D1Geometry> {
        // SAFETY: only makes them.
        unsafe {
            let factory = self.context().GetFactory()?;
            let each = areas.iter().map(|area| {
                let one = factory.CreateRectangleGeometry(&rect(*area))?;
                Ok(Some(one.cast()?))
            });
            let each: Vec<Option<ID2D1Geometry>> = each.collect::<Result<_>>()?;
            factory
                .CreateGeometryGroup(D2D1_FILL_MODE_WINDING, &each)?
                .cast()
        }
    }

    fn inks(
        &self,
        layout: &IDWriteTextLayout,
        text: &str,
        colours: &[(Range<usize>, Color)],
    ) -> Inks {
        let all = DWRITE_TEXT_RANGE {
            startPosition: 0,
            length: u32::MAX,
        };
        // SAFETY: the layout is this thread's. It may have the brushes of the last time.
        let _ = unsafe { layout.SetDrawingEffect(None, all) };
        let mut brushes: Vec<(Color, ID2D1SolidColorBrush)> = Vec::new();
        let mut units = Units::new(text);
        let mut before = 0;
        for (range, colour) in colours {
            let start = units.upto(range.start.max(before));
            before = range.end.max(before);
            let end = units.upto(before);
            if !brushes.iter().any(|(of, _)| of == colour) {
                // SAFETY: only makes one, of its own: others would change with it.
                let brush = unsafe { self.context().CreateSolidColorBrush(&color(*colour), None) };
                brushes.extend(brush.ok().map(|brush| (*colour, brush)));
            }
            let Some((_, brush)) = brushes.iter().find(|(of, _)| of == colour) else {
                continue;
            };
            let range = DWRITE_TEXT_RANGE {
                startPosition: start as u32,
                length: (end - start) as u32,
            };
            // SAFETY: the layout keeps the brush for as long as it has it.
            let _ = unsafe { layout.SetDrawingEffect(brush, range) };
        }
        Inks {
            of: Some(self.context().clone()),
            colours: colours.to_vec(),
            brushes,
        }
    }

    fn written(&self, code: &Code) -> Result<IDWriteTextLayout> {
        let text: Vec<u16> = code.text.encode_utf16().collect();
        let format = self.format(code.size)?;
        let room = if code.wraps { code.room.max(1.0) } else { 0.0 };
        // SAFETY: the text outlives the call, which copies it, and the layout is nobody else's.
        unsafe {
            let writing = &self.tools().writing;
            let layout = writing.CreateTextLayout(&text, &format, room, f32::MAX)?;
            let uniform = DWRITE_LINE_SPACING_METHOD_UNIFORM;
            layout.SetLineSpacing(uniform, code.high, (code.high * BASE).round())?;
            layout.SetIncrementalTabStop(code.tab.max(1.0))?;
            if code.wraps {
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
            }
            if code.from_right {
                layout.SetReadingDirection(DWRITE_READING_DIRECTION_RIGHT_TO_LEFT)?;
            }
            Ok(layout)
        }
    }

    fn format(&self, size: f32) -> Result<IDWriteTextFormat> {
        let mut last = self.tools().code.borrow_mut();
        if let Some((_, format)) = last.as_ref().filter(|(of, _)| *of == size) {
            return Ok(format.clone());
        }
        // SAFETY: nothing but what is made here is changed.
        let format = unsafe {
            let format = self.tools().writing.CreateTextFormat(
                FONT,
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("zh-CN"),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format
        };
        *last = Some((size, format.clone()));
        Ok(format)
    }
}

/// Goes through a text once, to say of places in bytes where they are in units of UTF-16, and the other way round.
pub(crate) struct Units<'a> {
    left: std::str::Chars<'a>,
    bytes: usize,
    units: usize,
}

impl Units<'_> {
    pub fn new(text: &str) -> Units<'_> {
        Units {
            left: text.chars(),
            bytes: 0,
            units: 0,
        }
    }

    fn step(&mut self) -> bool {
        let Some(c) = self.left.next() else {
            return false;
        };
        self.bytes += c.len_utf8();
        self.units += c.len_utf16();
        true
    }

    /// How many bytes the next so many units are.
    pub fn take(&mut self, units: usize) -> usize {
        let (before, end) = (self.bytes, self.units + units);
        while self.units < end && self.step() {}
        self.bytes - before
    }

    /// How many units there are up to that byte.
    pub fn upto(&mut self, byte: usize) -> usize {
        while self.bytes < byte && self.step() {}
        self.units
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_told_in_both() {
        let text = "a中😀b";
        let mut units = Units::new(text);
        assert_eq!([1, 1, 2, 1, 1].map(|n| units.take(n)), [1, 3, 4, 1, 0]);
        let mut units = Units::new(text);
        assert_eq!(
            [0, 1, 4, 8, 9, 9].map(|n| units.upto(n)),
            [0, 1, 2, 4, 5, 5]
        );
    }
}

//! Text whose characters are as wide as each other, as code is written: measured character by character for a body that lays
//! out its lines itself, or laid out by Windows where it goes from the right to the left.

use std::ops::Range;

use windows::core::{w, Result};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;

use crate::canvas::Painter;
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
#[derive(Clone, Debug, PartialEq)]
pub struct Laid(IDWriteTextLayout);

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
                let mut wide = about.width;
                if !code.wraps {
                    // What begins at the right begins at the right of that.
                    let whole = about.widthIncludingTrailingWhitespace.ceil();
                    layout.SetMaxWidth(code.room.max(whole))?;
                    wide = whole;
                }
                let mut count = about.lineCount;
                let mut all = vec![DWRITE_LINE_METRICS::default(); count as usize];
                layout.GetLineMetrics(Some(&mut all), &mut count)?;
                let mut long = Units::new(code.text);
                let long = all.iter().map(|row| long.take(row.length as usize));
                Ok(Rows {
                    long: long.collect(),
                    wide,
                    laid: Some(Laid(layout.clone())),
                })
            }
        });
        laid.unwrap_or_default()
    }

    /// Draws it from there on, each of the ranges (in bytes) in its colour, and what is in none in that of the text.
    pub fn code(&self, code: &Code, at: (f32, f32), colours: &[(Range<usize>, Color)]) {
        if let Ok(layout) = self.written(code) {
            self.laid(&Laid(layout), code.text, at, colours);
        }
    }

    /// The same of what is laid out already, which was `text`.
    pub fn laid(
        &self,
        Laid(layout): &Laid,
        text: &str,
        at: (f32, f32),
        colours: &[(Range<usize>, Color)],
    ) {
        let Some(plain) = self.brush(self.look.text) else {
            return;
        };
        let all = DWRITE_TEXT_RANGE {
            startPosition: 0,
            length: u32::MAX,
        };
        // SAFETY: the layout is this thread's. It may have the colours of the last time.
        let _ = unsafe { layout.SetDrawingEffect(None, all) };
        let mut units = Units::new(text);
        let mut before = 0;
        for (range, colour) in colours {
            let start = units.upto(range.start.max(before));
            before = range.end.max(before);
            let end = units.upto(before);
            let Some(brush) = self.brush(*colour) else {
                continue;
            };
            let range = DWRITE_TEXT_RANGE {
                startPosition: start as u32,
                length: (end - start) as u32,
            };
            // SAFETY: the layout keeps the brush for as long as it has it.
            let _ = unsafe { layout.SetDrawingEffect(&brush, range) };
        }
        let at = windows_numerics::Vector2 { x: at.0, y: at.1 };
        // SAFETY: between `BeginDraw` and `EndDraw`, which says what went wrong.
        unsafe {
            let how = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
            self.context().DrawTextLayout(at, layout, &plain, how);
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
struct Units<'a> {
    left: std::str::Chars<'a>,
    bytes: usize,
    units: usize,
}

impl Units<'_> {
    fn new(text: &str) -> Units<'_> {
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
    fn take(&mut self, units: usize) -> usize {
        let (before, end) = (self.bytes, self.units + units);
        while self.units < end && self.step() {}
        self.bytes - before
    }

    /// How many units there are up to that byte.
    fn upto(&mut self, byte: usize) -> usize {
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

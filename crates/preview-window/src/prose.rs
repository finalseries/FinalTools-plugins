//! Text as it is read and not as code is: in letters of different width, some of them bold or slanted, broken into rows where
//! Windows would break them.
//!
//! Chinese is in Microsoft YaHei from the start. Windows finds a font that has the letters for one that has not, but looks for
//! it anew for each part of a text, and for a long one that takes longer than anybody waits. In that font the quotes that curl
//! are as wide as a sign, which tears an “it’s” apart, so that what has no signs is in Segoe UI.

use std::ops::Range;

use windows::core::{w, Result, PCWSTR};
use windows::Win32::Graphics::DirectWrite::*;

use crate::canvas::Painter;
use crate::code::{Laid, Units};

/// Whose signs there are most of. The same sign may look different in each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Script {
    #[default]
    Chinese,
    Japanese,
    Korean,
    /// There are none of them.
    Latin,
}

impl Script {
    fn font(self) -> (PCWSTR, PCWSTR) {
        match self {
            Script::Chinese => (w!("Microsoft YaHei"), w!("zh-CN")),
            Script::Japanese => (w!("Yu Gothic UI"), w!("ja-JP")),
            Script::Korean => (w!("Malgun Gothic"), w!("ko-KR")),
            // What is said between may still be Chinese.
            Script::Latin => (w!("Segoe UI"), w!("zh-CN")),
        }
    }
}

/// How some of the letters are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Face {
    pub is_bold: bool,
    pub is_slanted: bool,
    pub is_struck: bool,
    pub is_under: bool,
    /// All as wide as each other, as code is.
    pub is_code: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Aligned {
    /// Where the text begins, which is the right for one from the right to the left.
    #[default]
    Start,
    Left,
    Middle,
    Right,
}

/// A text and how it is to be laid out. A `\n` in it ends a row.
#[derive(Clone, Copy, Debug)]
pub struct Prose<'a> {
    pub text: &'a str,
    /// Of the letters, in units.
    pub size: f32,
    /// From one row to the next, in units.
    pub high: f32,
    /// How wide a row may be. None for as wide as it gets.
    pub room: Option<f32>,
    pub script: Script,
    pub aligned: Aligned,
    /// It begins at the right.
    pub from_right: bool,
    /// Parts of it in bytes, one after another. What is in none has nothing of all that.
    pub faces: &'a [(Range<usize>, Face)],
}

impl Prose<'_> {
    /// How far down in a row that is so high the letters stand.
    pub fn base(high: f32) -> f32 {
        (high * BASE).round()
    }
}

/// How Windows laid out a [`Prose`]: rows that are all as high.
#[derive(Clone, Debug, Default)]
pub struct Set {
    /// Where each begins, in bytes. There is always one.
    pub rows: Vec<usize>,
    /// Of the widest.
    pub wide: f32,
    /// To draw it with ([`Painter::laid`]).
    pub laid: Option<Laid>,
}

/// The letters of code beside others, that look larger than they are.
const CODE: f32 = 0.93;
/// Where the letters stand in a row, of its height.
const BASE: f32 = 0.73;
/// So many fonts are kept for the next time.
const KEPT: usize = 16;

impl Painter<'_> {
    pub fn set(&self, prose: &Prose) -> Set {
        self.lay_prose(prose).unwrap_or_else(|_| Set {
            rows: vec![0],
            ..Set::default()
        })
    }

    fn lay_prose(&self, prose: &Prose) -> Result<Set> {
        let text: Vec<u16> = prose.text.encode_utf16().collect();
        let format = self.prose_format(prose.script, prose.size)?;
        // SAFETY: the text outlives the call, which copies it. The layout is nobody else's, and what is written to outlives
        // the calls and has the room they are told of.
        unsafe {
            let writing = &self.tools().writing;
            let room = prose.room.map_or(0.0, |room| room.max(1.0));
            let layout = writing.CreateTextLayout(&text, &format, room, f32::MAX)?;
            let uniform = DWRITE_LINE_SPACING_METHOD_UNIFORM;
            layout.SetLineSpacing(uniform, prose.high, Prose::base(prose.high))?;
            if prose.room.is_none() {
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            }
            if prose.from_right {
                layout.SetReadingDirection(DWRITE_READING_DIRECTION_RIGHT_TO_LEFT)?;
            }
            layout.SetTextAlignment(match (prose.aligned, prose.from_right) {
                (Aligned::Middle, _) => DWRITE_TEXT_ALIGNMENT_CENTER,
                (Aligned::Left, true) | (Aligned::Right, false) => DWRITE_TEXT_ALIGNMENT_TRAILING,
                _ => DWRITE_TEXT_ALIGNMENT_LEADING,
            })?;
            let mut units = Units::new(prose.text);
            for (range, face) in prose.faces {
                let start = units.upto(range.start);
                let range = DWRITE_TEXT_RANGE {
                    startPosition: start as u32,
                    length: (units.upto(range.end) - start) as u32,
                };
                if face.is_code {
                    layout.SetFontFamilyName(w!("Consolas"), range)?;
                    layout.SetFontSize(prose.size * CODE, range)?;
                }
                if face.is_bold {
                    layout.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, range)?;
                }
                if face.is_slanted {
                    layout.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, range)?;
                }
                if face.is_struck {
                    layout.SetStrikethrough(true, range)?;
                }
                if face.is_under {
                    layout.SetUnderline(true, range)?;
                }
            }
            let mut about = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut about)?;
            let mut count = about.lineCount;
            let mut all = vec![DWRITE_LINE_METRICS::default(); count as usize];
            layout.GetLineMetrics(Some(&mut all), &mut count)?;
            let (mut units, mut at) = (Units::new(prose.text), 0);
            let rows = all.iter().map(|row| {
                let start = at;
                at += units.take(row.length as usize);
                start
            });
            let mut rows: Vec<_> = rows.collect();
            if rows.is_empty() {
                rows.push(0);
            }
            Ok(Set {
                rows,
                wide: about.width,
                laid: Some(layout.into()),
            })
        }
    }

    fn prose_format(&self, script: Script, size: f32) -> Result<IDWriteTextFormat> {
        let mut kept = self.tools().prose.borrow_mut();
        let is_it = |(of, _): &&((Script, f32), _)| *of == (script, size);
        if let Some((_, format)) = kept.iter().find(is_it) {
            return Ok(format.clone());
        }
        let (font, language) = script.font();
        // SAFETY: nothing but what is made here is changed; the names are there as long as the process.
        let format = unsafe {
            let format = self.tools().writing.CreateTextFormat(
                font,
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                language,
            )?;
            // An address may be long and without a space.
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
            format
        };
        if kept.len() == KEPT {
            kept.remove(0);
        }
        kept.push(((script, size), format.clone()));
        Ok(format)
    }
}

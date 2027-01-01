//! Code that is in something else, such as a document: many pieces of it, each in its own language, in the colours and with
//! the characters a file of it has. Whoever has them says where they are seen, and only that much is measured.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

use preview_window::Painter;

use crate::body::{colour, Ink, Paint};
use crate::doc::{Doc, COLOURED};
use crate::lex::{self, Class, Lang, Span};
use crate::line::{Line, Near, Room, Row};
use crate::seek::Over;

/// All pieces, one after another. It is made beside the thread that draws.
#[derive(Debug, Default)]
pub struct Listing {
    pub(crate) doc: Doc,
}

/// Lines that were measured. They are kept as long as they are seen.
#[derive(Debug, Default)]
pub struct Lines {
    lines: BTreeMap<usize, Line>,
    seen: Vec<usize>,
}

/// How the lines are seen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Of the letters, and from one row to the next, in units.
    pub size: f32,
    pub high: f32,
    /// How far they are moved to the left, and how much of them there is room for.
    pub left: f32,
    pub room: f32,
}

/// The colours letters may have besides that of the text and of what is quiet.
pub fn colours(is_dark: bool) -> [preview_window::look::Color; 6] {
    [
        Class::Word,
        Class::Text,
        Class::Note,
        Class::Number,
        Class::Name,
        Class::Gone,
    ]
    .map(|class| colour(class, is_dark))
}

impl Listing {
    /// Of texts, each with what its language is called: an extension, or a name people have for it. What is none of
    /// those that are known is not coloured. Says also which lines each of them has. None if it is not wanted any more.
    pub fn new<'a>(
        all: impl Iterator<Item = (&'a str, &'a str)>,
        stop: &AtomicBool,
    ) -> Option<(Listing, Vec<Range<u32>>)> {
        let (mut text, mut spans, mut places) = (String::new(), Vec::new(), Vec::new());
        let mut lines = 0;
        for (code, language) in all {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            let same: Cow<str> = if memchr::memchr(b'\r', code.as_bytes()).is_some() {
                code.replace("\r\n", "\n").replace('\r', "\n").into()
            } else {
                code.into()
            };
            let code = &*same;
            let from = text.len() as u32;
            if let Some(lang) = Lang::named(language).filter(|_| code.len() <= COLOURED) {
                spans.extend(lex::colour(code, lang).into_iter().map(|span| Span {
                    start: from + span.start,
                    end: from + span.end,
                    ..span
                }));
            }
            let first = lines;
            if !code.is_empty() {
                lines += memchr::memchr_iter(b'\n', code.as_bytes()).count() as u32 + 1;
                text.push_str(code);
                text.push('\n');
            }
            places.push(first..lines);
        }
        let mut doc = Doc::new(text);
        doc.set_spans(spans);
        Some((Listing { doc }, places))
    }

    /// How many rows a line has: one more if it is too long to be shown, that says so.
    pub fn rows(&self, line: usize) -> usize {
        1 + usize::from(self.doc.line(line).1 > 0)
    }

    pub fn text(&self, line: usize) -> &str {
        self.doc.text(self.doc.line(line).0)
    }

    /// Where these lines are in all of the text, with what ends each of them.
    pub fn range(&self, lines: Range<usize>) -> Range<usize> {
        let start = self.doc.line(lines.start).0.start;
        let last = lines.end.checked_sub(1).filter(|_| !lines.is_empty());
        start..last.map_or(start, |last| self.doc.next(last))
    }

    /// All of the text.
    pub fn all(&self) -> &str {
        self.doc.text(0..self.doc.end())
    }

    /// The line with that byte in it, or in what ends it.
    pub fn line_of(&self, at: usize) -> usize {
        self.doc.line_of(at)
    }
}

impl Lines {
    /// Those that are not drawn again until the next time are let go of.
    pub fn begin(&mut self) {
        let seen = std::mem::take(&mut self.seen);
        self.lines.retain(|line, _| seen.contains(line));
    }

    /// All of them are to be measured anew.
    pub fn forget(&mut self) {
        self.lines.clear();
    }

    fn room(ink: &Ink, look: Look) -> Room {
        Room {
            wide: None,
            digit: ink.digit(),
            seen: look.room / look.size,
            size: (look.size, look.high),
        }
    }

    /// How wide the widest of these lines is as far as that is known. There is always something to move on to as long as not
    /// all of it is.
    pub fn wide(
        &mut self,
        to: &Painter,
        listing: &Listing,
        lines: Range<usize>,
        look: Look,
    ) -> f32 {
        let (size, high) = (look.size, look.high);
        let ink = Ink { to, size, high };
        let (doc, room) = (&listing.doc, Lines::room(&ink, look));
        let mut wide = 0.0_f32;
        for n in lines {
            let line = self.lines.entry(n).or_insert_with(|| {
                let (range, left) = doc.line(n);
                Line::new(range.clone(), left, doc.text(range), true)
            });
            line.fit(room);
            let text = doc.text(line.range.clone());
            let more = line.reach((look.left + look.room) / size, text, &ink);
            wide = wide.max(line.wide * size + if more { look.room } else { 0.0 });
        }
        wide
    }

    /// Has a line measured up to that byte of the text.
    pub fn reach(&mut self, to: &Painter, listing: &Listing, at: usize, look: Look) {
        let line = listing.line_of(at);
        self.wide(to, listing, line..line + 1, look);
        let (size, high) = (look.size, look.high);
        if let Some(line) = self.lines.get_mut(&line) {
            let text = listing.doc.text(line.range.clone());
            let at = at.saturating_sub(line.range.start);
            line.reach_at(at, text, &Ink { to, size, high });
        }
    }

    /// The place in the text that is nearest to `x` in that line, or where the character `under` it begins. That is from
    /// where the line begins, in units. None if it was not measured.
    pub fn at(&self, line: usize, x: f32, size: f32, under: bool) -> Option<usize> {
        let line = self.lines.get(&line)?;
        let near = if under { Near::Under } else { Near::Edge };
        let at = line.at_x(&line.first()?, x / size, near);
        Some(line.range.start + at)
    }

    /// How far from where its line begins that place is.
    pub fn x_of(&self, line: usize, at: usize, size: f32) -> Option<f32> {
        let line = self.lines.get(&line)?;
        let at = at.clamp(line.range.start, line.range.end) - line.range.start;
        Some(line.x_of(&line.first()?, at) * size)
    }

    /// Where that part of the text is in a line: how far from its beginning, and how wide.
    pub fn areas(&self, line: usize, part: &Range<usize>, size: f32) -> Vec<(f32, f32)> {
        let Some((line, row)) = self.lines.get(&line).and_then(|l| Some((l, l.first()?))) else {
            return Vec::new();
        };
        let within = |at: usize| at.clamp(line.range.start, line.range.end) - line.range.start;
        let part = within(part.start)..within(part.end);
        let areas = line.areas(&row, &[part]).into_iter();
        areas.map(|(_, x, w)| (x * size, w * size)).collect()
    }

    /// Draws these lines from there on, with what is `over` them, and says how wide they are.
    pub fn draw(
        &mut self,
        to: &Painter,
        listing: &Listing,
        lines: Range<usize>,
        (x, y): (f32, f32),
        look: Look,
        over: Option<Over>,
    ) -> f32 {
        let (size, high) = (look.size, look.high);
        let ink = Ink { to, size, high };
        let doc = &listing.doc;
        let paint = Paint {
            doc,
            look: to.look,
            over,
        };
        let wide = self.wide(to, listing, lines.clone(), look);
        let end = x + look.room;
        let x = x - look.left;
        let mut all = Vec::with_capacity(lines.len());
        let mut below = y;
        for n in lines {
            self.seen.push(n);
            let Some(line) = self.lines.get_mut(&n) else {
                continue;
            };
            let text = doc.text(line.range.clone());
            let mut rows = 0;
            while let Some(row) = line.row(rows, text, &ink) {
                let behind = paint.behind(&ink, line, &row, (x, below), end);
                all.push((n, row, below, behind));
                rows += 1;
                below += high;
            }
        }
        for (n, row, y, behind) in &all {
            let line = &self.lines[n];
            if let Row::Left(_) = row {
                let says = line.says(row);
                let quiet = [(0..says.len(), to.look.quiet)];
                to.code(&ink.code(&says), (x + look.left, *y), &quiet);
            } else {
                paint.letters(&ink, line, row, (x, *y), end, std::slice::from_ref(behind));
            }
        }
        wide
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_piece_has_its_own_lines_and_language() {
        let all = [
            ("let a = 1;\n\nb", "Rust"),
            ("", "rs"),
            ("# x\r\n", "python,ignore"),
            ("# x", "nobody knows"),
        ];
        let stop = AtomicBool::new(false);
        let (listing, places) = Listing::new(all.into_iter(), &stop).unwrap();
        assert_eq!(places, [0..3, 3..3, 3..5, 5..6]);
        let lines: Vec<_> = (0..6).map(|n| listing.text(n)).collect();
        assert_eq!(lines, ["let a = 1;", "", "b", "# x", "", "# x"]);
        let spans = |line| listing.doc.spans(&listing.doc.line(line).0).to_vec();
        let word = spans(0)[0];
        assert_eq!((word.start, word.end, word.class), (0, 3, Class::Word));
        assert_eq!(spans(3)[0].class, Class::Note);
        assert_eq!((spans(2), spans(5)), (vec![], vec![]));
        assert_eq!(&listing.all()[listing.range(0..3)], "let a = 1;\n\nb\n");
        assert_eq!(&listing.all()[listing.range(5..6)], "# x\n");
        assert_eq!(
            listing.range(3..3),
            listing.range(3..4).start..listing.range(3..4).start
        );
        stop.store(true, Ordering::Relaxed);
        assert!(Listing::new(all.into_iter(), &stop).is_none());
    }
}

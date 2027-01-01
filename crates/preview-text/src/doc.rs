//! A text as it is shown: where its lines are, which encoding it was read in, and what is coloured in it. It is made once,
//! beside the thread that draws, and does not change.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use memchr::{memchr, memchr2, memchr2_iter};

use crate::character::Characters;
use crate::encoding::{Chosen, Encoding};
use crate::lex::{self, Lang, Span};

/// No more characters of a line are shown.
pub(crate) const LONGEST: usize = 20_000;
/// A longer text is not coloured.
pub(crate) const COLOURED: usize = 1 << 20;
/// The beginning of each so many lines is written down, and those in between are looked for.
const EVERY: usize = 32;

#[derive(Debug, Default)]
pub(crate) struct Doc {
    text: String,
    lines: usize,
    starts: Vec<u32>,
    /// The lines that are too long, in order.
    long: Vec<Long>,
    spans: Vec<Span>,
    pub encoding: Option<Encoding>,
    pub guessed: bool,
    pub broken: bool,
}

/// A byte of a line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Place {
    pub line: usize,
    pub at: usize,
}

/// What is to be on the clipboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Copied {
    pub text: String,
    /// Some of it is not shown, and not in it.
    pub cut: bool,
    /// There was a character in it that no clipboard has, and there is another one in its place.
    pub nul: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Long {
    line: usize,
    /// Where what is shown of it ends, and where the line does.
    end: u32,
    stop: u32,
    /// How many characters come after that.
    left: usize,
}

/// What a [`Doc`] is made of.
#[derive(Clone, Debug)]
pub(crate) struct Source {
    pub parts: Vec<Arc<[u8]>>,
    /// There is more of the file than these.
    pub is_cut: bool,
    /// The person wants this one.
    pub encoding: Option<Encoding>,
    pub system: Encoding,
    pub lang: Option<Lang>,
}

impl Source {
    /// None if it is not wanted any more.
    pub fn read(self, stop: &AtomicBool) -> Option<Doc> {
        let goes_on = || (!stop.load(Ordering::Relaxed)).then_some(());
        let bytes = self.parts.concat();
        drop(self.parts);
        let is_coloured = bytes.len() <= COLOURED;
        let chosen = self.encoding.map(|encoding| Chosen {
            encoding,
            guessed: false,
        });
        let Chosen { encoding, guessed } =
            chosen.unwrap_or_else(|| Chosen::of(&bytes, self.is_cut, self.system));
        goes_on()?;
        let decoded = encoding.decode(&bytes, self.is_cut);
        drop(bytes);
        goes_on()?;
        let mut doc = Doc::new(decoded.text);
        goes_on()?;
        if let Some(lang) = self.lang.filter(|_| is_coloured) {
            doc.spans = lex::colour(&doc.text, lang);
        }
        (doc.encoding, doc.guessed, doc.broken) = (Some(encoding), guessed, decoded.broken);
        goes_on().map(|()| doc)
    }
}

impl Doc {
    pub fn set_spans(&mut self, spans: Vec<Span>) {
        self.spans = spans;
    }

    /// Every CR, LF, and CR with LF ends a line, and what follows the last of them is one if there is anything.
    pub fn new(text: String) -> Doc {
        Doc::of(text, LONGEST)
    }

    /// The same where a line is shown up to `longest` characters.
    fn of(text: String, longest: usize) -> Doc {
        let bytes = text.as_bytes();
        let mut doc = Doc::default();
        let mut start = 0;
        let mut ends = memchr2_iter(b'\r', b'\n', bytes);
        while start < bytes.len() {
            let end = ends.next().unwrap_or(bytes.len());
            if end < start {
                // The LF of a CR.
                continue;
            }
            if doc.lines.is_multiple_of(EVERY) {
                doc.starts.push(start as u32);
            }
            if end - start > longest {
                let line = &text[start..end];
                let (shown, left) = if line.is_ascii() {
                    // CRLF is the only multi-byte ASCII grapheme, and line endings are already excluded.
                    (start + longest, line.len() - longest)
                } else {
                    let mut rest = Characters(line);
                    rest.nth(longest - 1);
                    (end - rest.0.len(), hidden_count(rest))
                };
                if left > 0 {
                    doc.long.push(Long {
                        line: doc.lines,
                        end: shown as u32,
                        stop: end as u32,
                        left,
                    });
                }
            }
            doc.lines += 1;
            start = after(bytes, end);
        }
        doc.text = text;
        doc
    }

    /// A text with pieces of others in it: each from there on is `lines` of that one, of which no more is shown here than there.
    /// Of the lines that are in none all is.
    pub fn with(text: String, pieces: &[(usize, Range<usize>)], of: &Doc) -> Doc {
        let mut doc = Doc::of(text, usize::MAX);
        let mut long = Vec::new();
        for (at, lines) in pieces {
            let first = of.long.partition_point(|long| long.line < lines.start);
            let within = of.long[first..].iter();
            let mut within = within.take_while(|long| long.line < lines.end).peekable();
            if within.peek().is_some() {
                let line = doc.line_of(*at);
                // It may be further on than there, or not as far.
                let (from, at) = (of.line(lines.start).0.start as u32, *at as u32);
                long.extend(within.map(|long| Long {
                    line: line + long.line - lines.start,
                    end: long.end - from + at,
                    stop: long.stop - from + at,
                    left: long.left,
                }));
            }
        }
        doc.long = long;
        doc
    }

    pub fn lines(&self) -> usize {
        self.lines
    }

    pub fn text(&self, range: Range<usize>) -> &str {
        &self.text[range]
    }

    /// What is shown of a line, and how many characters are not.
    pub fn line(&self, line: usize) -> (Range<usize>, usize) {
        let bytes = self.text.as_bytes();
        let start = self.starts.get(line / EVERY).filter(|_| line < self.lines);
        let Some(&start) = start else {
            return (0..0, 0);
        };
        let i = self.long.partition_point(|long| long.line < line);
        let mut first = line / EVERY * EVERY;
        let mut start = start as usize;
        // The last truncated line in this block also tells us where the next one starts.
        if let Some(prev) = self.long[..i].last().filter(|prev| prev.line >= first) {
            first = prev.line + 1;
            start = after(bytes, prev.stop as usize);
        }
        for _ in first..line {
            start = after(bytes, line_end(bytes, start));
        }
        match self.long.get(i) {
            Some(long) if long.line == line => (start..long.end as usize, long.left),
            _ => (start..line_end(bytes, start), 0),
        }
    }

    /// Where the text ends.
    pub fn end(&self) -> usize {
        self.text.len()
    }

    pub fn has_long(&self) -> bool {
        !self.long.is_empty()
    }

    /// The line with that byte in it, or in what ends it.
    pub fn line_of(&self, at: usize) -> usize {
        let block = self.starts.partition_point(|start| *start as usize <= at);
        if block == 0 {
            return 0;
        }
        let bytes = self.text.as_bytes();
        let mut line = (block - 1) * EVERY;
        let mut start = self.starts[block - 1] as usize;
        let mut i = self.long.partition_point(|long| long.line < line);
        while line + 1 < (block * EVERY).min(self.lines) {
            let end = match self.long.get(i) {
                Some(long) if long.line == line => {
                    i += 1;
                    long.stop as usize
                }
                _ => line_end(bytes, start),
            };
            start = after(bytes, end);
            if start > at {
                break;
            }
            line += 1;
        }
        line
    }

    /// Where the line after it begins, or would.
    pub fn next(&self, line: usize) -> usize {
        let (range, _) = self.line(line);
        let end = match self.long.binary_search_by_key(&line, |long| long.line) {
            Ok(n) => self.long[n].stop as usize,
            Err(_) => range.end,
        };
        after(self.text.as_bytes(), end).min(self.text.len())
    }

    /// Whether something ends that line, and not only the text.
    pub fn ends(&self, line: usize) -> bool {
        let next = self.next(line);
        next > self.line(line).0.start && self.text[..next].ends_with(['\r', '\n'])
    }

    /// Where that is in its line. What is not shown is at the end of what is.
    pub fn place(&self, at: usize) -> Place {
        let line = self.line_of(at);
        let (range, _) = self.line(line);
        let at = at.clamp(range.start, range.end) - range.start;
        Place { line, at }
    }

    pub fn offset(&self, place: Place) -> usize {
        self.line(place.line).0.start + place.at
    }

    /// Where the first part of that range ends that is not shown, if there is one.
    pub fn hidden(&self, range: &Range<usize>) -> Option<usize> {
        let n = self
            .long
            .partition_point(|long| long.stop as usize <= range.start);
        let long = self.long.get(n)?;
        ((long.end as usize) < range.end).then_some(long.stop as usize)
    }

    /// That part of the text as it is in the file, but for what is not shown.
    pub fn copy(&self, range: Range<usize>) -> Copied {
        let mut text = String::new();
        let mut at = range.start;
        let from = self
            .long
            .partition_point(|long| long.stop as usize <= range.start);
        let mut cut = false;
        for long in &self.long[from..] {
            let (end, stop) = (long.end as usize, long.stop as usize);
            if end >= range.end {
                break;
            }
            text.push_str(&self.text[at..end.max(at)]);
            at = stop.min(range.end);
            cut = true;
        }
        text.push_str(&self.text[at..range.end]);
        // Whoever pastes it would have nothing of what comes after one.
        let nul = memchr(0, text.as_bytes()).is_some();
        if nul {
            text = text.replace('\0', "\u{FFFD}");
        }
        Copied { text, cut, nul }
    }

    /// What is coloured in that part of the text.
    pub fn spans(&self, range: &Range<usize>) -> &[Span] {
        let from = self
            .spans
            .partition_point(|s| s.end as usize <= range.start);
        let spans = &self.spans[from..];
        &spans[..spans.partition_point(|s| (s.start as usize) < range.end)]
    }
}

/// The rest of one line, starting at a character boundary and excluding CR and LF.
fn hidden_count(mut rest: Characters<'_>) -> usize {
    const BLOCK: usize = 256;
    let mut count = 0;
    let mut misses = 0;
    // Stop looking for ASCII runs in dense text.
    while misses < 8 && rest.0.len() >= BLOCK {
        if rest.0.as_bytes()[..BLOCK].is_ascii() {
            // Two ASCII bytes here are always separate. The last may join a mark after the block.
            rest.0 = &rest.0[BLOCK - 1..];
            count += BLOCK - 1;
            misses = 0;
        } else {
            count += rest.by_ref().take(64).count();
            misses += 1;
        }
    }
    count + rest.count()
}

fn line_end(bytes: &[u8], start: usize) -> usize {
    memchr2(b'\r', b'\n', &bytes[start..]).map_or(bytes.len(), |n| start + n)
}

/// Where the line begins that comes after the one that ends there.
fn after(bytes: &[u8], end: usize) -> usize {
    match bytes.get(end..) {
        Some([b'\r', b'\n', ..]) => end + 2,
        _ => end + 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        let doc = Doc::new(text.into());
        let line = |n| doc.text(doc.line(n).0).to_string();
        (0..doc.lines()).map(line).collect()
    }

    #[test]
    fn each_kind_of_end_counts_once() {
        assert_eq!(lines("a\r\nb\nc\rd"), ["a", "b", "c", "d"]);
        assert_eq!(lines("a\n"), ["a"]);
        assert_eq!(lines("\r\r\n\n\ra"), ["", "", "", "", "a"]);
        assert_eq!(lines(" \r\n"), [" "]);
        assert_eq!(lines(""), [""; 0]);
        // Not what else Unicode has.
        assert_eq!(lines("a\u{2028}b\u{85}c\x0Bd").len(), 1);
    }

    #[test]
    fn each_line_is_found() {
        let ends = ["\n", "\r\n", "\r"];
        let text: String = (0..1_000).map(|n| format!("{n}{}", ends[n % 3])).collect();
        let doc = Doc::new(text);
        assert_eq!(doc.lines(), 1_000);
        for n in 0..1_000 {
            assert_eq!(doc.text(doc.line(n).0), n.to_string());
        }
        assert_eq!(doc.line(1_000).0.len(), 0);
        assert_eq!(doc.line(5_000).0.len(), 0);
        assert_eq!(Doc::new("a".into()).line(1), (0..0, 0));
        assert_eq!(Doc::new("a\n".into()).line(1), (0..0, 0));
    }

    #[test]
    fn a_line_is_shown_up_to_20_000_characters() {
        for one in ["a", "中", "e\u{301}", "👨‍👩‍👧"] {
            let line = one.repeat(LONGEST);
            let doc = Doc::new(format!("{line}\n{line}{one}\nb\n{line}{one}{one}"));
            assert_eq!(doc.lines(), 4);
            for (n, left) in [0, 1, 0, 2].into_iter().enumerate() {
                let (range, is) = doc.line(n);
                let shown = if n == 2 { "b" } else { &line };
                assert!(is == left && doc.text(range) == shown, "{one} {n}");
            }
        }
    }

    #[test]
    fn a_piece_of_another_text_is_as_long_as_it_is_there() {
        let long = "a".repeat(LONGEST + 5);
        let code = Doc::new(format!("b\n{long}\nc\n{long}\n"));
        let before = format!("{long}\n");
        let text = format!("{before}b\n{long}\nd\nc\n{long}\n{long}");
        let second = text.find("c\n").unwrap();
        let doc = Doc::with(text, &[(before.len(), 0..2), (second, 2..4)], &code);
        let left: Vec<_> = (0..doc.lines()).map(|n| doc.line(n).1).collect();
        assert_eq!(left, [0, 0, 5, 0, 0, 5, 0]);
        assert_eq!(doc.line(5).0.len(), LONGEST);
        assert!(doc.has_long() && doc.copy(0..doc.end()).cut);
    }

    #[test]
    fn ascii_controls_count_once_and_line_endings_do_not_count() {
        let shown = "a".repeat(LONGEST - 2) + "\t\0";
        for ending in ["\r", "\n", "\r\n"] {
            let doc = Doc::new(format!("x\n{shown}\x0B\x1B\x7F{ending}y"));
            assert_eq!(doc.line(1), (2..2 + LONGEST, 3));
            assert_eq!(doc.next(1), 2 + LONGEST + 3 + ending.len());
            assert_eq!(doc.text(doc.line(2).0), "y");
        }
    }

    #[test]
    fn a_non_ascii_suffix_can_extend_the_last_visible_character() {
        let prefix = "a".repeat(LONGEST);
        let shown = format!("{prefix}\u{301}");
        let doc = Doc::new(format!("{shown}\n{shown}b👩‍🚀"));
        assert_eq!(doc.line(0), (0..shown.len(), 0));
        let (range, left) = doc.line(1);
        assert_eq!(doc.text(range), shown);
        assert_eq!(left, 2);
    }

    #[test]
    fn hidden_ascii_runs_end_on_character_boundaries() {
        let shown = "a".repeat(LONGEST) + "\u{301}";
        for n in [255, 256, 257, 510, 511, 512] {
            let run = "x".repeat(n);
            let tail = format!("{run}\u{301}👩‍🚀\t\0{run}\u{fe0f}中");
            let doc = Doc::new(format!("{shown}{tail}\r\nnext"));
            assert_eq!(doc.line(0), (0..shown.len(), 2 * n + 4));
            assert_eq!(doc.text(doc.line(1).0), "next");
        }
    }

    #[test]
    fn places_are_in_lines() {
        let text: String = (0..100)
            .map(|n| "ab".repeat(n % 3) + ["\n", "\r\n"][n % 2])
            .collect();
        let doc = Doc::new(text.clone());
        let mut line = 0;
        for at in 0..text.len() {
            while doc.next(line) <= at {
                line += 1;
            }
            assert_eq!(doc.line_of(at), line, "{at}");
            let place = doc.place(at);
            assert_eq!(place.line, line);
            assert_eq!(doc.offset(place), at.min(doc.line(line).0.end));
        }
        assert_eq!(doc.place(text.len()), Place { line: 99, at: 0 });
        assert_eq!(Doc::default().place(0), Place::default());
        assert_eq!(Doc::default().next(0), 0);
    }

    #[test]
    fn every_byte_belongs_to_its_line_even_after_truncation() {
        let long = "a".repeat(LONGEST);
        let mut text = String::new();
        let mut lines = Vec::new();
        for n in 0..=64 {
            let start = text.len();
            let truncated = matches!(n, 0 | 2 | 31 | 32 | 34 | 64);
            text.push_str(if truncated { &long } else { "中" });
            let shown = start..text.len();
            if truncated {
                text.push_str("尾巴");
            }
            if n < 64 {
                text.push_str(["\r", "\n", "\r\n"][n % 3]);
            }
            lines.push((shown, if truncated { 2 } else { 0 }, text.len()));
        }
        let doc = Doc::new(text);
        for (line, (shown, left, next)) in lines.into_iter().enumerate() {
            assert_eq!(doc.line(line), (shown.clone(), left));
            assert_eq!(doc.next(line), next);
            for byte in shown.start..next {
                let at = byte.min(shown.end) - shown.start;
                assert_eq!(doc.place(byte), Place { line, at }, "{byte}");
            }
        }
        let last = Place {
            line: 64,
            at: LONGEST,
        };
        assert_eq!(doc.place(doc.end()), last);
    }

    #[test]
    fn what_is_copied_is_what_is_in_the_file() {
        let long = "é".repeat(LONGEST);
        let doc = Doc::new(format!("a\tb\r\n{long}xyz\r\u{202E}\0c\n"));
        let end = doc.end();
        let tail = 5 + long.len();
        let copy = |range| {
            let copied = doc.copy(range);
            (copied.text, copied.cut, copied.nul)
        };
        assert_eq!(copy(0..5), ("a\tb\r\n".into(), false, false));
        let whole = format!("a\tb\r\n{long}\r\u{202E}\u{FFFD}c\n");
        assert_eq!(copy(0..end), (whole, true, true));
        assert_eq!(copy(tail - 2..tail), ("é".into(), false, false));
        assert_eq!(copy(tail..tail + 4), ("\r".into(), true, false));
        assert_eq!(copy(tail + 1..tail + 2), (String::new(), true, false));
        assert_eq!(copy(tail + 3..tail + 4), ("\r".into(), false, false));
        assert_eq!(doc.hidden(&(0..tail)), None);
        assert_eq!(doc.hidden(&(tail - 2..tail + 1)), Some(tail + 3));
        assert_eq!(doc.hidden(&(tail + 3..end)), None);
    }

    #[test]
    fn a_text_is_read_as_it_is_wanted() {
        let mut source = Source {
            parts: vec![
                b"\xA4\xA4".to_vec().into(),
                b"\xA4\xE5\r\n\xA4".to_vec().into(),
            ],
            is_cut: true,
            encoding: None,
            system: Encoding::BIG5,
            lang: None,
        };
        let go = AtomicBool::new(false);
        let doc = source.clone().read(&go).unwrap();
        assert_eq!(doc.text, "中文\r\n");
        assert_eq!((doc.encoding, doc.guessed), (Some(Encoding::BIG5), true));
        source.encoding = Some(Encoding::WINDOWS_1252);
        let doc = source.clone().read(&go).unwrap();
        assert_eq!((doc.text(0..8), doc.guessed), ("¤¤¤å", false));
        assert!(source.read(&AtomicBool::new(true)).is_none());
    }

    #[test]
    fn a_piece_may_be_further_on_than_it_was_or_not_as_far() {
        let long = "a".repeat(LONGEST + 5);
        let of = Doc::new(format!("first\nsecond\n{long}\nlast"));
        let piece = format!("{long}\nlast");
        for before in ["", "x\n", "this is more than there was before\n"] {
            let doc = Doc::with(format!("{before}{piece}"), &[(before.len(), 2..4)], &of);
            let line = before.lines().count();
            let start = before.len();
            assert_eq!(doc.line(line), (start..start + LONGEST, 5));
            assert_eq!(doc.text(doc.line(line + 1).0), "last");
        }
    }
}

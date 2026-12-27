//! A text as it is shown: where its lines are, which encoding it was read in, and what is coloured in it. It is made once,
//! beside the thread that draws, and does not change.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use memchr::{memchr2, memchr2_iter};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Long {
    line: usize,
    /// Where what is shown of it ends.
    end: u32,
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
    /// Every CR, LF, and CR with LF ends a line, and what follows the last of them is one if there is anything.
    pub fn new(text: String) -> Doc {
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
            if end - start > LONGEST {
                let mut rest = Characters(&text[start..end]);
                if rest.by_ref().take(LONGEST).count() == LONGEST && !rest.0.is_empty() {
                    doc.long.push(Long {
                        line: doc.lines,
                        end: (end - rest.0.len()) as u32,
                        left: rest.count(),
                    });
                }
            }
            doc.lines += 1;
            start = after(bytes, end);
        }
        doc.text = text;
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
        let end = |start: usize| {
            let end = memchr2(b'\r', b'\n', &bytes[start..]);
            end.map_or(bytes.len(), |n| start + n)
        };
        let mut start = start as usize;
        for _ in 0..line % EVERY {
            start = after(bytes, end(start));
        }
        match self.long.binary_search_by_key(&line, |long| long.line) {
            Ok(n) => (start..self.long[n].end as usize, self.long[n].left),
            Err(_) => (start..end(start), 0),
        }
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
}

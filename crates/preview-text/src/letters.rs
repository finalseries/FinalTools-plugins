//! The characters, words and lines of a text, as somebody goes through it.

use std::ops::Range;
use std::sync::atomic::AtomicBool;

use preview_window::body::{Letters, Unit};
use unicode_segmentation::UnicodeSegmentation;
use windows::core::{w, HSTRING};
use windows::Data::Text::WordsSegmenter;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::Globalization::{LCMapStringEx, LCMAP_SIMPLIFIED_CHINESE};

use crate::character::{is_between, show, Characters};
use crate::doc::Doc;
use crate::find::scan;

/// No word is looked for further away than this, in bytes.
const FAR: usize = 16 << 10;
/// So many characters around it are looked at to tell a word that is not between spaces.
const AROUND: usize = 64;

impl Letters for Doc {
    fn end(&self) -> usize {
        self.end()
    }

    fn text(&self, part: Range<usize>, most: usize) -> String {
        let mut text = String::new();
        if part.is_empty() {
            return text;
        }
        let mut n = self.line_of(part.start);
        let mut start = part.start;
        while start < part.end && text.len() < most {
            let (line, _) = self.line(n);
            let next = self.next(n);
            let end = part.end.min(line.end);
            for one in Characters(self.text(start.min(end)..end)) {
                if text.len() >= most {
                    break;
                }
                show(one, &mut text);
            }
            let has_end = part.end > line.end && self.ends(n);
            if has_end && text.len() < most {
                text.push('\n');
            }
            (start, n) = (next, n + 1);
        }
        text
    }

    fn unit(&self, unit: Unit, at: usize) -> Range<usize> {
        let at = self.text(0..self.end()).floor_char_boundary(at);
        let n = self.line_of(at);
        let ((line, _), next) = (self.line(n), self.next(n));
        if unit == Unit::Line {
            return line.start..next;
        }
        // What ends a line is one, with what is not shown before it.
        if at >= line.end {
            return line.end..next;
        }
        let line = around(self.text(0..line.end), line.start, at);
        let text = self.text(line.clone());
        let at = at - line.start;
        let one = if unit == Unit::Word {
            with_spaces(text, at)
        } else {
            character(text, at)
        };
        line.start + one.start..line.start + one.end
    }

    fn find(
        &self,
        what: &str,
        mut part: Range<usize>,
        last: bool,
        exact: bool,
    ) -> Option<Range<usize>> {
        let stop = AtomicBool::new(false);
        let search = |range| {
            let mut found = None;
            scan(self, what, exact, last, range, &stop, |one| {
                found = Some(one);
                last
            });
            found
        };

        // Avoid rebuilding the finder for long queries.
        if last && (1..=256).contains(&what.len()) {
            let text = self.text(0..self.end());
            // Try a short tail first, then a larger piece for less frequent matches.
            for size in [8 << 10, 256 << 10] {
                if part.len() <= 2 * size {
                    break;
                }
                let split = part.end - size;
                // Without a nearby boundary, scan may have to count characters from the start again.
                if !(split - 64..=split).rev().any(|at| is_between(text, at)) {
                    break;
                }
                if let Some(hit) = search(split..part.end) {
                    return Some(hit);
                }
                // Keep enough bytes for a match starting one byte before the split.
                part.end = split + what.len() - 1;
            }
        }
        search(part)
    }
}

/// Of the line that begins at `start` and goes up to the end of `text`, as much around `at` as is looked at: all of it, unless
/// that would take long.
pub(crate) fn around(text: &str, start: usize, at: usize) -> Range<usize> {
    let near = |to: usize, from: usize| {
        let to = text.floor_char_boundary(to);
        let codes = text[from..to].char_indices().rev().take(FAR / 16);
        let mut places = codes.map(|(n, _)| from + n);
        places.find(|at| is_between(text, *at)).unwrap_or(to)
    };
    let from = if at - start > FAR {
        near(at - FAR, start)
    } else {
        start
    };
    let to = if text.len() - at > FAR {
        near(at + FAR, text.ceil_char_boundary(at + 1))
    } else {
        text.len()
    };
    from..to
}

fn character(text: &str, at: usize) -> Range<usize> {
    let mut start = 0;
    for one in Characters(text) {
        let end = start + one.len();
        if at < end {
            return start..end;
        }
        start = end;
    }
    start..start
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{3000}')
}

/// The characters of a line, and which of them are spaces: with a mark on it, it is none.
struct Spaced<'a> {
    text: &'a str,
    /// Where each begins.
    all: Vec<(usize, bool)>,
}

impl Spaced<'_> {
    fn new(text: &str) -> Spaced<'_> {
        let mut at = 0;
        let all = Characters(text).map(|one| {
            let start = at;
            at += one.len();
            let mut codes = one.chars();
            (
                start,
                codes.next().is_some_and(is_space) && codes.next().is_none(),
            )
        });
        Spaced {
            text,
            all: all.collect(),
        }
    }

    fn start(&self, n: usize) -> usize {
        self.all.get(n).map_or(self.text.len(), |(start, _)| *start)
    }

    /// The number of the first that begins there or later.
    fn from(&self, at: usize) -> usize {
        self.all.partition_point(|(start, _)| *start < at)
    }

    /// All around that one that are spaces if it is one, or that are none.
    fn run(&self, n: usize) -> Range<usize> {
        let is = self.all[n].1;
        let before = self.all[..n].iter().rposition(|one| one.1 != is);
        let after = self.all[n..].iter().position(|one| one.1 != is);
        before.map_or(0, |n| n + 1)..after.map_or(self.all.len(), |more| n + more)
    }

    /// The word with that one in it, or the spaces.
    fn word(&self, n: usize) -> Range<usize> {
        let run = self.run(n);
        if self.all[n].1 {
            return run;
        }
        // Each belongs to the word it begins in.
        let from = self.start(run.start);
        let word = within(&self.text[from..self.start(run.end)], self.start(n) - from);
        self.from(from + word.start).min(n)..self.from(from + word.end).max(n + 1)
    }

    fn places(&self, part: Range<usize>) -> Range<usize> {
        self.start(part.start)..self.start(part.end)
    }
}

/// The word there, or the spaces.
pub(crate) fn word(text: &str, at: usize) -> Range<usize> {
    let all = Spaced::new(text);
    match all.from(at + 1).checked_sub(1).filter(|_| at < text.len()) {
        Some(n) => all.places(all.word(n)),
        None => at..at,
    }
}

/// With the spaces behind it, so that each begins where the one before it ends.
fn with_spaces(text: &str, at: usize) -> Range<usize> {
    let all = Spaced::new(text);
    let Some(n) = all.from(at + 1).checked_sub(1) else {
        return at..at;
    };
    let mut one = all.word(n);
    if all.all[n].1 {
        if let Some(before) = one.start.checked_sub(1) {
            one.start = all.word(before).start;
        }
    } else if all.all.get(one.end).is_some_and(|next| next.1) {
        one.end = all.run(one.end).end;
    }
    all.places(one)
}

/// The word in what has no spaces.
fn within(text: &str, at: usize) -> Range<usize> {
    let has_no_spaces = |c: &char| {
        matches!(u32::from(*c), 0x3005..=0x3007
            | 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF)
    };
    if text[at..].chars().next().filter(has_no_spaces).is_some() {
        if let Some(word) = by_windows(text, at) {
            return word;
        }
    }
    let whole = text
        .split_word_bound_indices()
        .find(|(start, one)| at < start + one.len());
    let Some((start, one)) = whole else {
        return at..text.len();
    };
    // `a.b` and `a:b` are one for who writes a text, and two for who writes a program. 1.5 is one for both.
    let bytes = one.as_bytes();
    let is_digit = |n: Option<usize>| n.and_then(|n| bytes.get(n)).is_some_and(u8::is_ascii_digit);
    let mut from = 0;
    for (n, _) in one.match_indices(['.', ':']) {
        if bytes[n] == b'.' && is_digit(n.checked_sub(1)) && is_digit(Some(n + 1)) {
            continue;
        }
        for end in [n, n + 1] {
            if (from..end).contains(&(at - start)) {
                return start + from..start + end;
            }
            from = end;
        }
    }
    start + from..start + one.len()
}

/// What Windows takes for a word in languages that are written without spaces.
fn by_windows(text: &str, at: usize) -> Option<Range<usize>> {
    let before = text[..at].char_indices().rev().take(AROUND).last();
    let from = before.map_or(at, |(n, _)| n);
    let end = text[at..].char_indices().nth(AROUND);
    let text = &text[from..end.map_or(text.len(), |(n, _)| at + n)];
    let is_japanese = text.contains(|c| ('ぁ'..='ヺ').contains(&c));
    let language = if is_japanese { "ja" } else { "zh-Hans" };
    let units = |text: &str| text.encode_utf16().count();
    let of = units(&text[..at - from]) as u32;
    let whole: Vec<u16> = text.encode_utf16().collect();
    // Not every Windows has the words of who writes it the other way.
    let whole = if is_japanese {
        whole
    } else {
        simplified(whole)
    };
    let words = WordsSegmenter::CreateWithLanguage(&HSTRING::from(language)).ok()?;
    let word = words.GetTokenAt(&HSTRING::from_wide(&whole), of).ok()?;
    let word = word.SourceTextSegment().ok()?;
    let word = word.StartPosition..word.StartPosition.checked_add(word.Length)?;
    if !word.contains(&of) {
        return None;
    }
    let byte = |unit: u32| {
        let mut units = 0;
        let mut all = text.char_indices();
        let found = all.find(|(_, c)| {
            units += c.len_utf16() as u32;
            units > unit
        });
        from + found.map_or(text.len(), |(n, _)| n)
    };
    Some(byte(word.start)..byte(word.end))
}

/// The same in the simplified letters of Chinese, one for one, or as it was.
#[allow(unsafe_code)]
fn simplified(text: Vec<u16>) -> Vec<u16> {
    let mut to = vec![0; text.len()];
    // SAFETY: it is told how much there is, and how much room for it.
    let count = unsafe {
        let how = LCMAP_SIMPLIFIED_CHINESE;
        LCMapStringEx(
            w!("zh-CN"),
            how,
            &text,
            Some(&mut to),
            None,
            None,
            LPARAM(0),
        )
    };
    if count as usize == text.len() {
        to
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::LONGEST;

    #[track_caller]
    fn word_at(text: &str, what: &str) {
        let start = text.find(what).unwrap();
        for (n, _) in what.char_indices() {
            assert_eq!(&text[word(text, start + n)], what, "{n}");
        }
    }

    #[test]
    fn a_line_as_long_as_a_file_is_gone_through_at_once() {
        for one in ["中文 ", "e\u{301}e\u{301} ", "ab cd. "] {
            let doc = Doc::with(one.repeat((4 << 20) / one.len()), &[], &Doc::default());
            let short = Doc::new(one.repeat(300));
            let far = doc.end() / 2 / one.len() * one.len();
            let since = std::time::Instant::now();
            for unit in [Unit::Character, Unit::Word] {
                for n in 0..one.len() {
                    // The same is around both.
                    let base = 100 * one.len();
                    let (is, there) = (short.unit(unit, base + n), doc.unit(unit, far + n));
                    assert_eq!(is.len(), there.len(), "{one:?} {unit:?} {n}");
                    assert_eq!(is.start + far, there.start + base);
                }
            }
            let took = since.elapsed();
            assert!(took.as_millis() < 1_500, "{one} {took:?}");
        }
        let text = "a".repeat(40_000) + "\u{301}" + &"b".repeat(40_000);
        let part = around(&text, 0, 40_000);
        assert!(part.contains(&40_000) && part.start > 0 && part.end < text.len());
    }

    #[test]
    fn a_word_is_what_a_person_takes_for_one() {
        word_at("let some_name = 1;", "some_name");
        word_at("let some_name = 1;", "=");
        word_at("a  \t b", "  \t ");
        word_at("self.page.get", "page");
        word_at("self.page.get", ".");
        word_at("std::mem", "mem");
        word_at("x = 1.5e3;", "1.5e3");
        word_at("v1.x", "v1");
        word_at("don't do", "don't");
        word_at("naïve e\u{301}te\u{301} b", "e\u{301}te\u{301}");
        word_at("a 👨‍👩‍👧 b", "👨‍👩‍👧");
        assert_eq!(word("", 0), 0..0);
        assert_eq!(word("ab", 2), 2..2);
    }

    #[test]
    fn windows_knows_the_words_without_spaces() {
        // However much there is of it, and whatever this Windows knows.
        let text = "我们使用电脑工作，".repeat(2_000);
        let at = text.len() / 2;
        assert!(word(&text, at).contains(&at));
        let has = |language: &str| {
            let words = WordsSegmenter::CreateWithLanguage(&HSTRING::from(language));
            let is = words.and_then(|words| words.ResolvedLanguage());
            is.is_ok_and(|is| is.to_string_lossy().starts_with(&language[..2]))
        };
        if !has("zh-Hans") || !has("ja") {
            eprintln!("this Windows does not know them");
            return;
        }
        word_at("今天我們使用電腦工作，明天休息。", "電腦");
        word_at("今天我们使用电脑工作，明天休息。", "电脑");
        word_at("今天我们使用电脑工作，明天休息。", "，");
        word_at("a中文b", "中文");
        word_at("これは日本語です", "日本語");
    }

    #[test]
    fn each_begins_where_the_one_before_it_ends() {
        let long = "ab ".repeat(LONGEST / 3) + "abcdef";
        let text = format!("  let \u{301} a.b = \"中文字 👨‍👩‍👧\";\r\n\n\te\u{301}\0x \r{long}\n最後");
        let doc = Doc::new(text.clone());
        for unit in [Unit::Character, Unit::Word, Unit::Line] {
            // The last ones are enough of the long line.
            let mut at = 0;
            while at < 80 {
                let one = doc.unit(unit, at);
                assert_eq!(one.start, at, "{unit:?}");
                for n in one.clone() {
                    assert_eq!(doc.unit(unit, n), one, "{unit:?} {n}");
                }
                at = one.end;
            }
            at = doc.end();
            while at > doc.end() - 40 {
                let one = doc.unit(unit, at - 1);
                assert_eq!(one.end, at, "{unit:?}");
                at = one.start;
            }
        }
        let start = text.find("ab ").unwrap();
        let shown = doc.line(doc.line_of(start)).0.end;
        // What is not shown is one with the end of its line.
        assert_eq!(doc.unit(Unit::Character, shown + 1), shown..text.len() - 6);
        assert_eq!(doc.unit(Unit::Line, 0), 0..text.find('\n').unwrap() + 1);
    }

    #[test]
    fn a_space_with_a_mark_is_no_space() {
        assert_eq!(with_spaces("a  \u{301} b", 0), 0..2);
        for text in [
            "a  \u{301} b",
            " \u{301}  a",
            "a \u{600} b",
            "a.\u{301}b  \u{301}\u{301}",
        ] {
            let mut at = 0;
            while at < text.len() {
                let one = with_spaces(text, at);
                assert_eq!(one.start, at, "{text:?}");
                for n in one.clone().filter(|n| text.is_char_boundary(*n)) {
                    assert_eq!(with_spaces(text, n), one, "{text:?} {n}");
                }
                at = one.end;
            }
        }
    }

    #[test]
    fn it_says_what_is_seen() {
        let doc = Doc::new("a\tb\r\n\u{202E}\0c\rd".into());
        let all = doc.end();
        let says = |part, most| Letters::text(&doc, part, most);
        assert_eq!(says(0..all, usize::MAX), "a\tb\n[U+202E]␀c\nd");
        assert_eq!(says(3..5, usize::MAX), "\n");
        assert_eq!(says(0..3, usize::MAX), "a\tb");
        assert_eq!(says(0..all, 2), "a\t");
        assert_eq!(says(2..2, usize::MAX), "");
        let long = Doc::new("a".repeat(LONGEST + 9));
        assert_eq!(
            Letters::text(&long, 0..long.end(), usize::MAX).len(),
            LONGEST
        );
    }

    #[test]
    fn reading_from_a_hidden_tail_continues_on_the_next_line() {
        let shown = "a".repeat(LONGEST);
        let doc = Doc::new(format!("{shown}xyz\r\n中\r{shown}xyz\nend"));
        let part = shown.len() + 1..doc.end();
        assert_eq!(Letters::text(&doc, part.clone(), 5), "\n中\n");
        assert_eq!(
            Letters::text(&doc, part, usize::MAX),
            format!("\n中\n{shown}\nend")
        );
    }

    #[test]
    fn a_screen_reader_can_look_for_something() {
        let doc = Doc::new("ab Ab ab".into());
        let find = |last, exact| Letters::find(&doc, "Ab", 0..8, last, exact);
        assert_eq!(
            [find(false, false), find(true, false)],
            [Some(0..2), Some(6..8)]
        );
        assert_eq!(
            [find(false, true), find(true, true)],
            [Some(3..5), Some(3..5)]
        );
        assert_eq!(Letters::find(&doc, "ab", 1..7, false, true), None);
        let doc = Doc::new("ababa".into());
        assert_eq!(Letters::find(&doc, "aba", 0..5, true, true), Some(2..5));
        assert_eq!(Letters::find(&doc, "aba", 0..5, false, true), Some(0..3));
    }

    #[test]
    fn the_last_match_can_cross_either_split_inside_a_character() {
        let before = "x\n".repeat(150_000);
        let at = before.len();
        let doc = Doc::new(format!("{before}文A{}", "x\n".repeat(140_000)));
        let what = "文a";
        for tail in [8192, 8192 + 262_144 - (what.len() - 1)] {
            let end = at + 1 + tail;
            assert_eq!(
                doc.find(what, 5..end, true, false),
                Some(at..at + what.len())
            );
            assert_eq!(doc.find(what, 5..end, true, true), None);
        }
    }

    #[test]
    fn looking_back_skips_hidden_and_partial_matches() {
        let text = format!(
            "aba\n{}ababa\n{}aba\naba\u{301}\naba",
            "x\n".repeat(9000),
            "x".repeat(LONGEST)
        );
        let at = text.find("ababa").unwrap();
        let doc = Doc::new(text);
        let part = 4..doc.end() - 1;
        assert_eq!(
            doc.find("aba", part.clone(), true, true),
            Some(at + 2..at + 5)
        );
        assert_eq!(doc.find("aba", at + 3..part.end, true, true), None);
        assert_eq!(doc.find("", part, true, true), None);
    }
}

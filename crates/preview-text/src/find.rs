//! Where something is written in a text.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

use memchr::memmem::Finder;

use crate::character::{is_between, Characters};
use crate::doc::Doc;

/// No more are found.
pub(crate) const MOST: usize = 100_000;
/// So much is looked through at a time.
const PIECE: usize = 256 << 10;

/// What came of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    /// Where each begins, in order.
    starts: Vec<u32>,
    /// Of all of them.
    long: usize,
    /// There are more than these.
    pub more: bool,
}

impl Found {
    pub fn len(&self) -> usize {
        self.starts.len()
    }

    pub fn get(&self, n: usize) -> Option<Range<usize>> {
        let start = *self.starts.get(n)? as usize;
        Some(start..start + self.long)
    }

    /// The number of the first that begins there or later: as many as there are if none does.
    pub fn from(&self, at: usize) -> usize {
        self.starts.partition_point(|start| (*start as usize) < at)
    }

    /// All but those of which something is in one of these parts, which are in order.
    pub fn beside(mut self, parts: &[Range<usize>]) -> Found {
        let long = self.long;
        self.starts.retain(|start| {
            let start = *start as usize;
            let n = parts.partition_point(|part| part.end <= start);
            parts.get(n).is_none_or(|part| part.start >= start + long)
        });
        self
    }

    /// The numbers of those of which something is in that part.
    pub fn within(&self, part: &Range<usize>) -> Range<usize> {
        let from = self.from((part.start + 1).saturating_sub(self.long));
        from..self.from(part.end).max(from)
    }
}

/// Finds it wherever it is seen, and one never begins in another. None if that is not wanted any more.
pub(crate) fn find(doc: &Doc, what: &str, exact: bool, stop: &AtomicBool) -> Option<Found> {
    let mut found = Found {
        long: what.len(),
        ..Found::default()
    };
    let whole = 0..doc.end();
    let is_done = scan(doc, what, exact, false, whole, stop, |at| {
        found.more = found.starts.len() == MOST;
        if !found.more {
            found.starts.push(at.start as u32);
        }
        !found.more
    });
    is_done.then_some(found)
}

/// Hands on each one in that part of the text for as long as `each` wants more. Only the letters of ASCII are the same if they
/// are large or small. `within`: one may begin in the one before it. False if it was stopped.
pub(crate) fn scan(
    doc: &Doc,
    what: &str,
    exact: bool,
    within: bool,
    part: Range<usize>,
    stop: &AtomicBool,
    mut each: impl FnMut(Range<usize>) -> bool,
) -> bool {
    if what.is_empty() {
        return true;
    }
    let same = |bytes| {
        if exact {
            Cow::Borrowed(bytes)
        } else {
            Cow::Owned(<[u8]>::to_ascii_lowercase(bytes))
        }
    };
    let finder = Finder::new(&same(what.as_bytes())).into_owned();
    let text = doc.text(0..doc.end());
    let (mut starts, mut ends) = (Edges::new(text), Edges::new(text));
    let mut from = part.start;
    // Whatever begins in a piece is found in it.
    while part.end.saturating_sub(from) >= what.len() {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        let end = (from + PIECE + what.len() - 1).min(part.end);
        let piece = same(&text.as_bytes()[from..end]);
        let next = end + 1 - what.len();
        let mut at = from;
        while let Some(n) = piece.get(at - from..).and_then(|rest| finder.find(rest)) {
            let one = at + n..at + n + what.len();
            if let Some(end) = doc.hidden(&one) {
                at = end;
            } else if !starts.is_one(one.start) || !ends.is_one(one.end) {
                // The next one may begin in this.
                at = one.start + 1;
            } else {
                at = if within { one.start + 1 } else { one.end };
                if !each(one) {
                    return true;
                }
            }
        }
        from = next.max(at);
    }
    true
}

/// Knows where characters end. Asked for one place after another it goes through the text once.
struct Edges<'a> {
    text: &'a str,
    /// One of them.
    at: usize,
}

impl Edges<'_> {
    fn new(text: &str) -> Edges<'_> {
        Edges { text, at: 0 }
    }

    fn is_one(&mut self, at: usize) -> bool {
        if is_between(self.text, at) {
            return true;
        }
        if !self.text.is_char_boundary(at) {
            return false;
        }
        // From the nearest one before it.
        let mut from = at;
        for c in self.text[..at].chars().rev() {
            from -= c.len_utf8();
            if from <= self.at && self.at <= at {
                from = self.at;
                break;
            }
            if is_between(self.text, from) {
                break;
            }
        }
        let mut rest = Characters(&self.text[from..]);
        while from < at {
            self.at = from;
            from += rest.next().map_or(1, str::len);
        }
        if from == at {
            self.at = at;
        }
        from == at
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::LONGEST;

    fn all(text: &str, what: &str, exact: bool) -> Vec<usize> {
        let found = find(&Doc::new(text.into()), what, exact, &AtomicBool::new(false));
        let found = found.unwrap();
        (0..found.len())
            .map(|n| found.get(n).unwrap().start)
            .collect()
    }

    #[test]
    fn it_is_found_as_it_is_written() {
        assert_eq!(all("aAa.*a", "A", false), [0, 1, 2, 5]);
        assert_eq!(all("aAa.*a", "A", true), [1]);
        assert_eq!(all("aAa.*a", ".*", false), [3]);
        assert_eq!(all("aaaaa", "aa", true), [0, 2]);
        assert_eq!(all("a b", " ", true), [1]);
        assert_eq!(all("中文中", "中", false), [0, 6]);
        assert_eq!(
            all("ÀàK\u{212A}k", "k", false),
            [4, 8],
            "only what ASCII has"
        );
        assert_eq!(all("a", "ab", false), [0; 0]);
        assert_eq!(all("a", "", false), [0; 0]);
        assert_eq!(all("", "a", false), [0; 0]);
    }

    #[test]
    fn no_character_is_found_by_half() {
        assert_eq!(all("e\u{301}e", "e", false), [3]);
        assert_eq!(all("👨‍👩‍👧👨", "👨", false), [18]);
        assert_eq!(all("👨‍👩‍👧", "👨‍👩‍👧", false), [0]);
        assert_eq!(all("a\u{301}aa\u{301}a", "a\u{301}a", false), [0, 4]);
        assert_eq!(all("\n\u{301}e", "\u{301}", false), [1]);
        assert_eq!(all("aa\u{301}aa", "aa", false), [4]);
    }

    #[test]
    fn what_is_not_shown_is_not_found() {
        let line = "ab".repeat(LONGEST / 2);
        let text = format!("{line}ab\nab{line}\nab");
        let all = all(&text, "ab", true);
        assert_eq!(all.len(), LONGEST + 1);
        assert_eq!(all[LONGEST / 2], LONGEST + 3);
        assert_eq!(*all.last().unwrap(), text.len() - 2);
    }

    #[test]
    fn one_is_found_wherever_the_pieces_end() {
        for before in PIECE - 5..PIECE + 3 {
            let text = "x\n".repeat(before / 2)
                + &"y".repeat(before % 2)
                + "Needle"
                + &"\nz".repeat(PIECE);
            assert_eq!(all(&text, "needle", false), [before]);
        }
        assert_eq!(
            all(&"ab".repeat(PIECE / 2), "ba", false).len(),
            LONGEST / 2 - 1
        );
    }

    #[test]
    fn no_more_than_100_000_are_found() {
        for (count, more) in [(MOST, false), (MOST + 1, true)] {
            let doc = Doc::new("a\n".repeat(count));
            let found = find(&doc, "A", false, &AtomicBool::new(false)).unwrap();
            assert_eq!((found.len(), found.more), (MOST, more));
        }
        let doc = Doc::new("a".into());
        assert_eq!(find(&doc, "a", false, &AtomicBool::new(true)), None);
    }

    #[test]
    fn those_in_a_part_are_told() {
        let found = find(
            &Doc::new("abc abc abc".into()),
            "abc",
            true,
            &AtomicBool::new(false),
        );
        let found = found.unwrap();
        assert_eq!(found.within(&(0..11)), 0..3);
        assert_eq!(found.within(&(2..5)), 0..2);
        assert_eq!(found.within(&(3..4)), 1..1);
        assert_eq!(found.within(&(11..11)), 3..3);
        assert_eq!((found.from(4), found.from(5), found.from(9)), (1, 2, 3));
    }

    /// Nothing that is written takes much longer than anything else.
    #[test]
    fn it_does_not_take_long() {
        let marks = "\u{301}".repeat(1_000);
        for (text, what) in [
            ("e\u{301}", "e"),
            ("\u{301}", marks.as_str()),
            ("a", &"a".repeat(1_000)),
            ("👨‍👩‍👧", "👩"),
        ] {
            let doc = Doc::new(text.repeat((512 << 10) / text.len()));
            let since = std::time::Instant::now();
            find(&doc, what, false, &AtomicBool::new(false)).unwrap();
            let took = since.elapsed();
            assert!(took.as_secs() < 5, "{text} {took:?}");
        }
    }
}

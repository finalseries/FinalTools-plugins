//! Plain text by the line, with a selection and undo.

use std::ops::Range;
use std::time::{Duration, Instant};

use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

/// Typing after a longer rest is undone by itself.
const REST: Duration = Duration::from_secs(2);
/// What is remembered to undo, in bytes.
const MEMORY: usize = 64 << 20;

/// A line and a byte in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub line: usize,
    pub at: usize,
}

struct Change {
    from: Place,
    gone: String,
    new: String,
    /// The selection before it.
    was: (Place, Place),
    /// The numbers of the texts before and after it.
    numbers: (u64, u64),
    when: Instant,
}

impl Change {
    fn bytes(&self) -> usize {
        self.gone.len() + self.new.len()
    }
}

struct Search {
    what: Box<str>,
    /// Last selection and its one-based position, or no matches anywhere.
    last: Option<(Range<Place>, usize, usize)>,
}

pub struct Buffer {
    lines: Vec<String>,
    /// Where the selection began, and where it goes on.
    pub anchor: Place,
    pub caret: Place,
    done: Vec<Change>,
    /// Bytes of deleted and inserted text in `done` alone.
    held: usize,
    undone: Vec<Change>,
    /// Every text gets a number, and undo goes back to the old one: equal numbers are equal texts.
    revision: u64,
    next: u64,
    /// End of the last change in `done`, independent of where the caret has moved.
    last_end: Option<Place>,
    search: Option<Box<Search>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Word,
    Chinese,
    Other,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if ('\u{2E80}'..='\u{9FFF}').contains(&c) && c.is_alphanumeric() {
        Class::Chinese
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Other
    }
}

/// The place after `text` put in at `from`.
fn after(from: Place, text: &str) -> Place {
    match text.rfind('\n') {
        Some(last) => Place {
            line: from.line + text.matches('\n').count(),
            at: text.len() - last - 1,
        },
        None => Place {
            line: from.line,
            at: from.at + text.len(),
        },
    }
}

impl Buffer {
    pub fn new(text: &str) -> Buffer {
        Buffer {
            lines: text.split('\n').map(String::from).collect(),
            anchor: Place::default(),
            caret: Place::default(),
            done: Vec::new(),
            held: 0,
            undone: Vec::new(),
            revision: 0,
            next: 1,
            last_end: None,
            search: None,
        }
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn end(&self) -> Place {
        let line = self.lines.len() - 1;
        Place {
            line,
            at: self.lines[line].len(),
        }
    }

    pub fn selection(&self) -> Range<Place> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    pub fn selected(&self) -> String {
        self.part(self.selection())
    }

    fn part(&self, range: Range<Place>) -> String {
        let (from, to) = (range.start, range.end);
        if from.line == to.line {
            return self.lines[from.line][from.at..to.at].into();
        }
        let mut out = String::from(&self.lines[from.line][from.at..]);
        for line in &self.lines[from.line + 1..to.line] {
            out.push('\n');
            out.push_str(line);
        }
        out.push('\n');
        out.push_str(&self.lines[to.line][..to.at]);
        out
    }

    fn put(&mut self, range: Range<Place>, text: &str) -> Place {
        // All text changes come through here, including undo and redo.
        self.search = None;
        let (from, to) = (range.start, range.end);
        if from.line == to.line && !text.contains('\n') {
            self.lines[from.line].replace_range(from.at..to.at, text);
            return Place {
                at: from.at + text.len(),
                ..from
            };
        }
        // Adding or removing a blank line leaves the following string intact.
        if from.at == 0 && to.at == 0 {
            if from == to && text == "\n" {
                self.lines.insert(from.line, String::new());
                return after(from, text);
            }
            if to.line == from.line + 1 && text.is_empty() && self.lines[from.line].is_empty() {
                self.lines.remove(from.line);
                return from;
            }
        }
        let tail = self.lines[to.line].split_off(to.at);
        self.lines[from.line].truncate(from.at);
        let mut new = text.split('\n');
        self.lines[from.line].push_str(new.next().unwrap_or_default());
        let more: Vec<String> = new.map(String::from).collect();
        let last = from.line + more.len();
        self.lines.splice(from.line + 1..=to.line, more);
        self.lines[last].push_str(&tail);
        after(from, text)
    }

    /// Puts `text` in place of the selection.
    pub fn insert(&mut self, text: &str) {
        self.replace(self.selection(), text);
    }

    pub fn replace(&mut self, range: Range<Place>, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if range.is_empty() && text.is_empty() {
            return;
        }
        let was = (self.anchor, self.caret);
        let gone = self.part(range.clone());
        let end = self.put(range.clone(), &text);
        (self.anchor, self.caret) = (end, end);
        self.undone.clear();
        self.held += gone.len() + text.len();
        let numbers = (self.revision, self.next);
        self.revision = self.next;
        self.next += 1;
        let previous_end = self.last_end.replace(end);
        // Letters typed one after the other are undone together, up to a word's end.
        if let Some(last) = self.done.last_mut() {
            let on = previous_end.unwrap_or_else(|| after(last.from, &last.new)) == range.start
                && gone.is_empty()
                && last.gone.is_empty()
                && last.when.elapsed() < REST
                && text != "\n"
                && !last.new.ends_with('\n')
                && !(last.new.ends_with(char::is_whitespace)
                    && !text.starts_with(char::is_whitespace));
            if on {
                last.new.push_str(&text);
                last.when = Instant::now();
                last.numbers.1 = self.revision;
                return;
            }
        }
        self.done.push(Change {
            from: range.start,
            gone,
            new: text,
            was,
            numbers,
            when: Instant::now(),
        });
        self.trim_history(MEMORY);
    }

    fn trim_history(&mut self, limit: usize) {
        // Keep at least the newest change and shift the remaining history only once.
        let mut remove = 0;
        while self.held > limit && remove + 1 < self.done.len() {
            self.held -= self.done[remove].bytes();
            remove += 1;
        }
        if remove != 0 {
            self.done.drain(..remove);
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(change) = self.done.pop() else {
            return false;
        };
        // The preceding change's end is only needed if typing resumes here.
        self.last_end = None;
        let end = after(change.from, &change.new);
        self.put(change.from..end, &change.gone);
        (self.anchor, self.caret) = change.was;
        self.revision = change.numbers.0;
        self.held -= change.bytes();
        self.undone.push(change);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(change) = self.undone.pop() else {
            return false;
        };
        let end = after(change.from, &change.gone);
        let end = self.put(change.from..end, &change.new);
        self.last_end = Some(end);
        (self.anchor, self.caret) = (end, end);
        self.revision = change.numbers.1;
        self.held += change.bytes();
        self.done.push(change);
        true
    }

    pub fn select(&mut self, to: Place, extend: bool) {
        self.caret = to;
        if !extend {
            self.anchor = to;
        }
    }

    pub fn select_all(&mut self) {
        self.anchor = Place::default();
        self.caret = self.end();
    }

    /// The next place in one direction, by the character as it is seen.
    pub fn beside(&self, from: Place, forward: bool) -> Place {
        let line = &self.lines[from.line];
        let mut cursor = GraphemeCursor::new(from.at, line.len(), true);
        let next = if forward {
            cursor.next_boundary(line, 0)
        } else {
            cursor.prev_boundary(line, 0)
        };
        match next.ok().flatten() {
            Some(at) => Place { at, ..from },
            None if forward && from.line + 1 < self.lines.len() => Place {
                line: from.line + 1,
                at: 0,
            },
            None if !forward && from.line > 0 => Place {
                line: from.line - 1,
                at: self.lines[from.line - 1].len(),
            },
            None => from,
        }
    }

    /// The next beginning of a word, or the one before. At an end of a line it goes on in the next.
    pub fn word(&self, from: Place, forward: bool) -> Place {
        match word(&self.lines[from.line], from.at, forward) {
            at if at == from.at => self.beside(from, forward),
            at => Place { at, ..from },
        }
    }

    /// Selects the word at a place, as a double click does.
    pub fn select_word(&mut self, at: Place) {
        let line = &self.lines[at.line];
        // These ASCII bytes are Word_Break=Other and not Extended_Pictographic.
        // WB999 always breaks *before* them. Include the separator itself since
        // a following combining mark or ZWJ can belong to it (WB4).
        let end = at.at.min(line.len());
        let start = if end >= 256 {
            // Bound the extra work for long words with no nearby separator.
            let from = end - 64;
            line.as_bytes()[from..end]
                .iter()
                .rposition(|b| matches!(b, b'{' | b'[' | b'='))
                .map_or(0, |i| from + i)
        } else {
            0
        };
        let line = &line[start..];
        let offset = at.at - start;
        let bounds = line.split_word_bound_indices();
        let word = bounds
            .map(|(i, word)| i..i + word.len())
            .find(|r| r.contains(&offset) || r.end == offset && r.end == line.len());
        if let Some(word) = word {
            self.anchor = Place {
                at: start + word.start,
                ..at
            };
            self.caret = Place {
                at: start + word.end,
                ..at
            };
        }
    }

    pub fn delete(&mut self, forward: bool, word: bool) {
        let mut range = self.selection();
        if range.is_empty() {
            let to = if word {
                self.word(self.caret, forward)
            } else {
                self.beside(self.caret, forward)
            };
            range = self.caret.min(to)..self.caret.max(to);
        }
        self.replace(range, "");
    }

    /// Replace the selected match, then advance once as the find bar does.
    pub(crate) fn replace_next(&mut self, what: &str, with: &str) -> Option<(usize, usize)> {
        let selected = self.selection();
        let line = selected.start.line;
        // Keep the extra line scan small even if most other lines are empty.
        let cached = self
            .search
            .as_ref()
            .filter(|s| &*s.what == what)
            .and_then(|s| s.last.as_ref())
            .filter(|(hit, _, _)| {
                *hit == selected
                    && self.lines.len() >= 64
                    && self.lines[line].len() + with.len() <= self.lines.len().min(4096)
                    && !with.contains(['\r', '\n'])
            });
        let Some((_, nth, all)) = cached else {
            self.insert(with);
            return self.find_and_select(what, true);
        };

        // Only this line can gain or lose matches, including overlaps at either end.
        let old = found(&self.lines[line], what);
        let before = nth - old.partition_point(|r| r.start <= selected.start.at);
        let elsewhere = all - old.len();
        drop(old);
        self.insert(with);
        let new = found(&self.lines[line], what);
        let total = elsewhere + new.len();
        // find skips starts before the caret, wrapping if it skipped every match.
        let last = if total == 0 {
            None
        } else {
            let skipped = before + new.partition_point(|r| r.start < self.caret.at);
            drop(new);
            let next = self.find(what, true)?;
            (self.anchor, self.caret) = (next.start, next.end);
            Some((next, skipped % total + 1, total))
        };
        let position = last.as_ref().map(|(_, nth, all)| (*nth, *all));
        self.search = Some(Box::new(Search {
            what: what.into(),
            last,
        }));
        position
    }

    /// Select a match and report its position and the total for the find bar.
    pub(super) fn find_and_select(&mut self, what: &str, forward: bool) -> Option<(usize, usize)> {
        let mut previous = self.search.take().filter(|s| &*s.what == what);
        if let Some(search) = &mut previous {
            let Some((hit, nth, all)) = &mut search.last else {
                self.search = previous;
                return None;
            };
            // found returns ordered, non-overlapping ranges. Starting from the
            // last match, find therefore moves exactly one place, even at wrap.
            if (self.anchor, self.caret) == (hit.start, hit.end) {
                if *all > 1 {
                    *hit = self.find(what, forward)?;
                    *nth = if forward {
                        *nth % *all + 1
                    } else if *nth == 1 {
                        *all
                    } else {
                        *nth - 1
                    };
                    (self.anchor, self.caret) = (hit.start, hit.end);
                }
                let position = (*nth, *all);
                self.search = previous;
                return Some(position);
            }
        }

        let last = self.find(what, forward).map(|hit| {
            let (mut nth, mut all) = (0, 0);
            for (n, line) in self.lines.iter().enumerate() {
                for found in found(line, what) {
                    all += 1;
                    if (n, found.start) <= (hit.start.line, hit.start.at) {
                        nth = all;
                    }
                }
            }
            (self.anchor, self.caret) = (hit.start, hit.end);
            (hit, nth, all)
        });
        let position = last.as_ref().map(|(_, nth, all)| (*nth, *all));
        // find lowercases its argument, while found expects an already lowercase query.
        if what.len() <= 4096 && !what.is_empty() && what == what.to_lowercase() {
            self.search = Some(Box::new(Search {
                what: what.into(),
                last,
            }));
        }
        position
    }

    /// The next `what` after the selection, or the one before it, going on at the other end. Case does not count.
    pub fn find(&self, what: &str, forward: bool) -> Option<Range<Place>> {
        let what = what.to_lowercase();
        let selection = self.selection();
        let n = self.lines.len();
        let from = if forward {
            selection.end
        } else {
            selection.start
        };
        for step in 0..=n {
            let line = if forward {
                (from.line + step) % n
            } else {
                (from.line + 2 * n - step) % n
            };
            let found = found(&self.lines[line], &what);
            let hit = if forward {
                let mut found = found.into_iter();
                found.find(|r| step > 0 || r.start >= from.at)
            } else {
                found.into_iter().rfind(|r| step > 0 || r.end <= from.at)
            };
            if let Some(r) = hit {
                return Some(Place { line, at: r.start }..Place { line, at: r.end });
            }
        }
        None
    }
}

// Adjacent ASCII word bytes are separate graphemes of the same class. Leave two
// for the grapheme walk: the outer one can join a prepend or a combining mark,
// and the inner one still establishes the word class in either direction.
fn word_interior(bytes: impl Iterator<Item = u8>) -> usize {
    bytes
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .count()
        .saturating_sub(2)
}

/// The next beginning of a word in a text, or the one before. `from` itself when there is none.
pub fn word(text: &str, from: usize, forward: bool) -> usize {
    // A character as it is seen, with all that is set on it.
    let kind = |seen: &str| seen.chars().next().map_or(Class::Other, class);
    if forward {
        let from = from + word_interior(text[from..].bytes());
        let mut rest = text[from..].grapheme_indices(true).peekable();
        let Some(first) = rest.peek().map(|(_, c)| kind(c)) else {
            return from;
        };
        while rest
            .next_if(|(_, c)| kind(c) == first && first != Class::Space)
            .is_some()
        {}
        while rest.next_if(|(_, c)| kind(c) == Class::Space).is_some() {}
        return rest.peek().map_or(text.len(), |(i, _)| from + i);
    }
    let from = from - word_interior(text[..from].bytes().rev());
    let mut rest = text[..from].grapheme_indices(true).rev().peekable();
    while rest.next_if(|(_, c)| kind(c) == Class::Space).is_some() {}
    let Some(first) = rest.peek().map(|(_, c)| kind(c)) else {
        return 0;
    };
    let mut at = 0;
    while let Some((i, _)) = rest.next_if(|(_, c)| kind(c) == first) {
        at = i;
    }
    at
}

/// Where a line has `what`, which is in small letters.
pub fn found(line: &str, what: &str) -> Vec<Range<usize>> {
    let ranges = |text: &str, needle: &str| {
        text.match_indices(needle)
            .map(|(i, m)| i..i + m.len())
            .collect()
    };
    if what.is_empty() {
        return Vec::new();
    }
    if line.is_ascii() {
        return ranges(&line.to_ascii_lowercase(), what);
    }
    // A sigma at the end of a word has a small letter of its own.
    let one = |c: char| if c == 'ς' { 'σ' } else { c };
    let what: String = what.chars().map(one).collect();
    let small = |c: char| c.to_lowercase().map(one);
    // Search unchanged text in place. Otherwise copy the unchanged prefix just once.
    let changes = |c: char| {
        if c.is_ascii() {
            c.is_ascii_uppercase()
        } else {
            small(c).ne([c])
        }
    };
    let Some(first) = line.find(changes) else {
        return ranges(line, &what);
    };
    let mut low = String::with_capacity(line.len());
    low.push_str(&line[..first]);
    let mut same_boundaries = true;
    for c in line[first..].chars() {
        if c.is_ascii() {
            low.push(c.to_ascii_lowercase());
            continue;
        }
        for (i, letter) in small(c).enumerate() {
            same_boundaries &= i == 0 && letter.len_utf8() == c.len_utf8();
            low.push(letter);
        }
    }
    // Match offsets are already line offsets if every character kept its byte boundaries.
    if same_boundaries {
        return ranges(&low, &what);
    }
    if !low.contains(&what) {
        return Vec::new();
    }
    // Small letters may be longer: where each character begins in `low`, and where in the line.
    let mut begins = Vec::with_capacity(line.len());
    let mut at = 0;
    for (i, c) in line.char_indices() {
        begins.push((at, i));
        at += small(c).map(char::len_utf8).sum::<usize>();
    }
    begins.push((at, line.len()));
    let real = |at: usize| {
        let found = begins.binary_search_by_key(&at, |b| b.0);
        found.ok().map(|i| begins[i].1)
    };
    // Knuth, Morris and Pratt: a place that ends within a character may have the beginning of one that does not, and no
    // byte is looked at again for that. `back` is how much of `what` still fits when the byte after a part does not.
    let what = what.as_bytes();
    let step = |back: &[usize], mut fits: usize, byte: u8| {
        while fits > 0 && what[fits] != byte {
            fits = back[fits - 1];
        }
        fits + usize::from(what[fits] == byte)
    };
    let mut back = vec![0; what.len()];
    for i in 1..what.len() {
        back[i] = step(&back, back[i - 1], what[i]);
    }
    let mut all = Vec::new();
    let mut fits = 0;
    for (i, byte) in low.bytes().enumerate() {
        fits = step(&back, fits, byte);
        if fits == what.len() {
            let place = (real(i + 1 - fits), real(i + 1));
            fits = if let (Some(from), Some(to)) = place {
                all.push(from..to);
                0
            } else {
                back[fits - 1]
            };
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(line: usize, at: usize) -> Place {
        Place { line, at }
    }

    #[test]
    fn double_click_and_delete_on_a_long_line() {
        let prefix = r#"{"user":"alice"},"#.repeat(4096);
        let mut b = Buffer::new(&format!("before\n{prefix}{{\"user\":\"alice\"}}\nafter"));
        b.select_word(at(1, prefix.len() + 11));
        assert_eq!(b.selected(), "alice");
        b.delete(true, false);
        assert_eq!(
            b.text(),
            format!("before\n{prefix}{{\"user\":\"\"}}\nafter")
        );
        let start = at(1, prefix.len() + 9);
        assert_eq!((b.anchor, b.caret), (start, start));
    }

    #[test]
    fn double_click_matches_forward_word_boundaries() {
        let prefix = "界".repeat(85);
        for separator in ["{", "[", "=", " ", ".", ",", "'"] {
            for tail in [
                "   \t  中文 abcカナ",
                "1,234.56 e.g. don't א\"ב",
                "\u{301}e\u{301} 🇦🇧🇨🇩🇪",
                "\u{200d}🙂👨‍👩‍👧‍👦\u{2060}!",
                "abcdefghijklmnopqrstuvwxyz0123456789abcdefghijklmnopqrstuvwxyz0123456789",
            ] {
                let line = format!("{prefix}1{separator}{tail}");
                let mut b = Buffer::new(&format!("before\n{line}\nafter"));
                for (start, word) in line.split_word_bound_indices() {
                    let end = start + word.len();
                    let expected = (at(1, start), at(1, end));
                    // Include interior UTF-8 bytes and the position after the last word.
                    for i in start.max(prefix.len())..end + usize::from(end == line.len()) {
                        b.select_all();
                        b.select_word(at(1, i));
                        assert_eq!((b.anchor, b.caret), expected, "{separator}{tail:?} at {i}");
                    }
                }
                b.select_all();
                b.select_word(at(1, usize::MAX));
                assert_eq!((b.anchor, b.caret), (Place::default(), b.end()));
            }
        }
    }

    #[test]
    fn held_counts_only_undoable_text() {
        let check = |b: &Buffer| {
            let bytes: usize = b.done.iter().map(|c| c.gone.len() + c.new.len()).sum();
            assert_eq!(b.held, bytes);
        };
        let mut b = Buffer::new("old");
        b.select_all();
        b.insert("字\r\n");
        check(&b);
        b.insert("a");
        b.insert("é");
        assert_eq!(b.done.len(), 2);
        check(&b);
        b.delete(false, false);
        check(&b);
        assert!(b.undo());
        check(&b);
        assert!(b.undo());
        check(&b);
        assert!(b.redo());
        check(&b);
        b.insert("!");
        assert!(!b.redo());
        check(&b);
        while b.undo() {
            check(&b);
        }
        assert_eq!(b.text(), "old");
    }

    #[test]
    fn trimming_history_keeps_the_newest_changes_that_fit() {
        let mut b = Buffer::new("");
        for text in ["\n", "a", "b", "\n", "字"] {
            b.insert(text);
        }
        b.trim_history(7);
        assert_eq!((b.done.len(), b.held), (4, 7));
        b.trim_history(4);
        assert_eq!((b.done.len(), b.held), (2, 4));
        assert!(b.undo());
        assert_eq!((b.revision(), b.held), (4, 1));
        assert!(b.undo());
        assert_eq!((b.revision(), b.held), (3, 0));
        assert_eq!(b.text(), "\nab");
        assert!(!b.undo());
        assert!(b.redo());
        assert!(b.redo());
        assert_eq!((b.revision(), b.held), (5, 4));
        assert_eq!(b.text(), "\nab\n字");
    }

    #[test]
    fn trimming_history_keeps_an_oversized_change() {
        let mut b = Buffer::new("old");
        b.insert("a");
        b.select_all();
        b.insert("b");
        b.trim_history(2);
        assert_eq!((b.done.len(), b.held), (1, 5));
        assert!(b.undo());
        assert_eq!(b.text(), "aold");
        assert!(!b.undo());
    }

    #[test]
    fn undo_goes_back_to_every_text() {
        let mut dice = 9u64;
        let mut roll = |n: usize| {
            dice = dice
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (dice >> 33) as usize % n
        };
        let mut b = Buffer::new("一二\nabc def\n\nx");
        let mut texts = vec![(b.revision(), b.text())];
        for _ in 0..500 {
            let mut any = || {
                let line = roll(b.lines().len());
                let ends: Vec<_> = b.lines()[line]
                    .char_indices()
                    .map(|(i, _)| i)
                    .chain([b.lines()[line].len()])
                    .collect();
                at(line, ends[roll(ends.len())])
            };
            let (x, y) = (any(), any());
            let new = ["", "字", "a\nb", "\n", "z", "\r\n"][roll(6)];
            b.replace(x.min(y)..x.max(y), new);
            texts.push((b.revision(), b.text()));
        }
        let last = b.text();
        while b.undo() {
            let known = texts.iter().find(|t| t.0 == b.revision()).unwrap();
            assert_eq!(known.1, b.text());
        }
        assert_eq!(b.text(), "一二\nabc def\n\nx");
        while b.redo() {}
        assert_eq!(b.text(), last);
    }

    #[test]
    fn replacing_and_deleting_inside_a_line_keeps_the_tail() {
        let mut b = Buffer::new("x\n左🙂右");
        b.select(at(1, "左🙂".len()), false);
        b.select(at(1, "左".len()), true);
        b.insert("e\u{301}");
        assert_eq!(b.text(), "x\n左e\u{301}右");
        let end = at(1, "左e\u{301}".len());
        assert_eq!((b.anchor, b.caret), (end, end));
        b.delete(false, false);
        assert_eq!(b.text(), "x\n左右");
        assert_eq!(b.caret, at(1, "左".len()));
        assert!(b.undo());
        assert!(b.undo());
        assert_eq!(b.selected(), "🙂");
        assert_eq!(b.caret, at(1, "左".len()));
        assert!(b.redo());
        assert_eq!(b.text(), "x\n左e\u{301}右");
        assert_eq!(b.caret, end);
    }

    #[test]
    fn line_start_break_keeps_the_following_string_through_undo_and_redo() {
        let mut b = Buffer::new("a\n字🙂\nz");
        let original = b.lines()[1].as_ptr();
        assert_eq!(b.find_and_select("字", true), Some((1, 1)));
        b.select(at(1, 0), false);
        b.insert("\r\n");
        assert!(b.search.is_none());
        assert_eq!(b.lines(), ["a", "", "字🙂", "z"]);
        assert_eq!(b.lines()[2].as_ptr(), original);
        assert_eq!((b.anchor, b.caret), (at(2, 0), at(2, 0)));
        assert!(b.undo());
        assert_eq!(b.lines(), ["a", "字🙂", "z"]);
        assert_eq!(b.lines()[1].as_ptr(), original);
        assert_eq!((b.anchor, b.caret), (at(1, 0), at(1, 0)));
        assert!(b.redo());
        assert_eq!(b.lines()[2].as_ptr(), original);
        assert_eq!((b.anchor, b.caret), (at(2, 0), at(2, 0)));
    }

    #[test]
    fn deleting_an_empty_line_restores_the_backward_selection_on_undo() {
        let mut b = Buffer::new("\n\n");
        b.select(at(2, 0), false);
        b.select(at(1, 0), true);
        b.delete(false, false);
        assert_eq!(b.lines(), ["", ""]);
        assert_eq!((b.anchor, b.caret), (at(1, 0), at(1, 0)));
        assert!(b.undo());
        assert_eq!(b.lines(), ["", "", ""]);
        assert_eq!((b.anchor, b.caret), (at(2, 0), at(1, 0)));
        assert!(b.redo());
        assert_eq!(b.text(), "\n");
    }

    #[test]
    fn pasting_line_breaks_and_replacing_across_them() {
        let mut b = Buffer::new("ab");
        b.select(at(0, 1), false);
        b.insert("x\r\n中\ry\n");
        assert_eq!(b.lines(), ["ax", "中", "y", "b"]);
        assert_eq!(b.caret, at(3, 0));
        b.replace(at(0, 2)..at(3, 0), "!");
        assert_eq!(b.text(), "ax!b");
        assert_eq!(b.caret, at(0, 3));
        assert!(b.undo());
        assert_eq!(b.lines(), ["ax", "中", "y", "b"]);
        assert!(b.undo());
        assert_eq!(b.text(), "ab");
    }

    #[test]
    fn letters_typed_are_one_step() {
        let mut b = Buffer::new("");
        for c in ["h", "i", " ", "y", "o", "\n", "a"] {
            b.insert(c);
        }
        let mut seen = Vec::new();
        while b.undo() {
            seen.push(b.text());
        }
        assert_eq!(seen, ["hi yo\n", "hi yo", "hi ", ""]);
        assert_eq!(b.revision(), 0);
    }

    #[test]
    fn typing_tracks_the_end_of_the_whole_change() {
        let mut b = Buffer::new("left|right");
        b.select(at(0, 4), false);
        for (text, steps) in [
            ("字\r\n🦊", 1),
            ("e\u{301}", 1),
            ("\n縮排", 1),
            ("\r", 2),
            ("a\nb\n", 3),
            ("文", 4),
        ] {
            b.insert(text);
            assert_eq!(b.done.len(), steps);
            let last = b.done.last().unwrap();
            assert_eq!(b.last_end, Some(after(last.from, &last.new)));
        }
        b.done.last_mut().unwrap().when -= REST;
        b.insert("x");
        assert!(b.undo());
        assert_eq!(b.text(), "left字\n🦊e\u{301}\n縮排\na\nb\n文|right");
    }

    #[test]
    fn typing_after_a_jump_undo_or_redo_uses_the_change_end() {
        let mut b = Buffer::new("");
        b.insert("甲\n乙");
        let end = b.caret;
        b.select(at(0, 0), false);
        b.insert("x");
        assert!(b.undo());
        assert_eq!(b.caret, at(0, 0));
        b.select(end, false);
        b.insert("丙");
        assert!(!b.redo());
        assert!(b.undo());
        assert_eq!(b.text(), "");
        assert!(b.redo());
        b.insert("丁");
        assert_eq!(b.text(), "甲\n乙丙丁");
        assert!(b.undo());
        assert_eq!(b.text(), "");
    }

    #[test]
    fn steps_by_character_and_by_word() {
        let b = Buffer::new("a👨‍👩‍👧b 中文，let_x = 1\nz");
        assert_eq!(b.beside(at(0, 1), true), at(0, 19));
        assert_eq!(b.beside(at(0, 19), false), at(0, 1));
        assert_eq!(b.beside(b.word(at(0, 30), true), true).line, 0);
        let line = b.lines()[0].len();
        assert_eq!(b.beside(at(0, line), true), at(1, 0));
        assert_eq!(b.beside(at(1, 0), false), at(0, line));
        let word = b.lines()[0].find("let").unwrap();
        assert_eq!(b.word(at(0, word + 3), false), at(0, word));
        assert_eq!(b.word(at(0, word), true), at(0, word + 6));
    }

    #[test]
    fn search_after_an_unchanged_prefix() {
        assert_eq!(found("中文abc中文", "中文"), [0..6, 9..15]);
        assert!(found("中文abc中文", "字").is_empty());
        assert_eq!(found("字abC字abc", "abc"), [3..6, 9..12]);
        assert_eq!(found("字σςΣσ", "ςσ"), [3..7, 7..11]);
        assert_eq!(found("字İi字İi", "i"), [5..6, 11..12]);
        assert_eq!(found("字K字k", "k"), [3..6, 9..10]);
    }

    #[test]
    fn search_keeps_original_byte_ranges() {
        assert_eq!(found("字ÉΣςσΣσ", "ςσ"), [5..9, 9..13]);
        // Two dotted I expansions cancel the Kelvin sign's shrinkage in the total byte count.
        assert_eq!(found("İİKİİK", "k"), [4..7, 11..14]);
        assert!(found("İİK", "i").is_empty());
    }

    #[test]
    fn letters_that_are_longer_when_small_and_marks_on_letters() {
        assert_eq!(found("İ ABC ẞabc", "abc"), [3..6, 10..13]);
        assert_eq!(found("ΟΔΟΣ οδος", &"ΟΔΟΣ".to_lowercase()), [0..8, 9..17]);
        assert!(found("İ", "i").is_empty());
        assert_eq!(found("İİi İi", &"İi".to_lowercase()), [2..5, 6..9]);
        let half = "İ".repeat(100_000);
        let what = format!("{half}i").to_lowercase();
        let line = format!("{half}{half}i");
        assert_eq!(found(&line, &what), vec![half.len()..line.len()]);
        // An accent that is a character of its own stays on its letter.
        let text = "e\u{301}te\u{301} x";
        assert_eq!(word(text, 0, true), text.len() - 1);
        assert_eq!(word(text, text.len() - 2, false), 0);
    }

    #[test]
    fn word_steps_keep_the_graphemes_at_both_ends() {
        let run = "ab_9".repeat(1024);
        let prefix = "\u{600}a";
        let text = format!("{prefix}{run}\u{301}\t \r\n👩‍💻!");
        let start = prefix.len();
        let end = start + run.len();
        let emoji = text.find('👩').unwrap();

        // The prepend makes the first 'a' part of a non-word grapheme.
        assert_eq!(word(&text, end, false), start);
        assert_eq!(word(&text, start, true), emoji);
        assert_eq!(word(&text, emoji, false), start);
        assert_eq!(word(&text, emoji, true), text.len());
    }

    #[test]
    fn selecting_and_deleting_a_long_word_stop_at_punctuation() {
        let run = "abc_123".repeat(100);
        let text = format!("({run})");
        let mut b = Buffer::new(&text);
        let start = at(0, 1);
        let end = at(0, 1 + run.len());
        b.select(end, false);
        b.select(b.word(end, false), true);
        assert_eq!((b.anchor, b.caret), (end, start));
        assert_eq!(b.selected(), run);

        for (from, forward) in [(start, true), (end, false)] {
            let mut b = Buffer::new(&text);
            b.select(from, false);
            b.delete(forward, true);
            assert_eq!(b.text(), "()");
            assert_eq!((b.anchor, b.caret), (start, start));
        }
    }

    #[test]
    fn find_goes_round() {
        let mut b = Buffer::new("One two\none\nthree 一");
        let first = b.find("one", true).unwrap();
        assert_eq!(first, at(0, 0)..at(0, 3));
        (b.anchor, b.caret) = (first.start, first.end);
        let second = b.find("ONE", true).unwrap();
        assert_eq!(second, at(1, 0)..at(1, 3));
        (b.anchor, b.caret) = (second.start, second.end);
        assert_eq!(b.find("one", true), Some(first.clone()));
        assert_eq!(b.find("one", false), Some(first));
        assert_eq!(b.find("一", true), Some(at(2, 6)..at(2, 9)));
        assert_eq!(b.find("nothing", true), None);
    }

    #[test]
    fn match_numbers_follow_the_selection_in_both_directions() {
        let mut b = Buffer::new("aaaaa\naa");
        for (forward, nth, start) in [
            (false, 3, at(1, 0)),
            (true, 1, at(0, 0)),
            (true, 2, at(0, 2)),
            (false, 1, at(0, 0)),
        ] {
            assert_eq!(b.find_and_select("aa", forward), Some((nth, 3)));
            assert_eq!(b.anchor, start);
            assert_eq!(b.selected(), "aa");
        }
        b.select(at(0, 4), false);
        b.select(at(0, 2), true);
        assert_eq!(b.find_and_select("aa", true), Some((3, 3)));
        assert_eq!(b.anchor, at(1, 0));
        assert_eq!(b.find_and_select("a", false), Some((5, 7)));
    }

    #[test]
    fn replacing_a_match_agrees_with_counting_the_whole_document() {
        for (line, what, with) in [
            ("aaaaaaa", "aa", "a"),
            ("ababa aba", "aba", "ababa"),
            ("Aa aa", "aa", ""),
            ("İ i\u{307} İ", "i\u{307}", "İİ"),
            ("Σ σ ς", "σ", "σ"),
            ("🙂字🙂", "🙂", "字🙂"),
            ("aa aa", "aa", "aa\r\naa"),
            ("aa aa", "aa", "\r"),
        ] {
            let text = format!("{line}\n{}{line}\n{line}", "\n".repeat(64));
            let mut b = Buffer::new(&text);
            let mut reference = Buffer::new(&text);
            for forward in [false, true, true, false, true, true] {
                assert_eq!(
                    b.find_and_select(what, forward),
                    reference.find_and_select(what, forward)
                );
                if reference.selected().to_lowercase() != what {
                    continue;
                }
                reference.insert(with);
                let expected = reference.find_and_select(what, true);
                assert_eq!(b.replace_next(what, with), expected);
                assert_eq!(b.lines(), reference.lines());
                assert_eq!((b.anchor, b.caret), (reference.anchor, reference.caret));
                assert_eq!(b.revision(), reference.revision());
            }
            while reference.undo() {
                assert!(b.undo());
                assert_eq!(b.lines(), reference.lines());
                assert_eq!((b.anchor, b.caret), (reference.anchor, reference.caret));
                assert!(b.search.is_none());
            }
            while reference.redo() {
                assert!(b.redo());
                assert_eq!(b.lines(), reference.lines());
                assert!(b.search.is_none());
            }
        }
    }

    #[test]
    fn replacing_a_manual_selection_uses_the_new_position_and_query() {
        let mut b = Buffer::new(&format!("one two one\n{}one two", "\n".repeat(64)));
        assert_eq!(b.find_and_select("one", true), Some((1, 3)));
        b.select(at(0, 11), false);
        b.select(at(0, 8), true);
        assert_eq!(b.replace_next("one", ""), Some((2, 2)));
        assert_eq!(b.anchor, at(65, 0));
        b.select(at(0, 4), false);
        b.select(at(0, 7), true);
        assert_eq!(b.replace_next("two", "two two"), Some((3, 3)));
        assert_eq!(b.anchor, at(65, 4));
    }

    #[test]
    fn match_numbers_do_not_survive_edits_or_undo_branches() {
        let mut b = Buffer::new("İ");
        let q = "i\u{307}";
        assert_eq!(b.find_and_select(q, true), Some((1, 1)));
        assert_eq!(b.find_and_select(q, false), Some((1, 1)));
        assert_eq!(b.selected(), "İ");
        b.insert("i\u{307}İ");
        let revision = b.revision();
        assert_eq!(b.find_and_select(q, true), Some((1, 2)));
        assert_eq!(b.selected(), q);
        assert_eq!(b.find_and_select(q, true), Some((2, 2)));
        assert_eq!(b.selected(), "İ");
        assert!(b.undo());
        assert_eq!(b.find_and_select(q, true), Some((1, 1)));
        assert!(b.redo());
        assert_eq!(b.revision(), revision);
        assert_eq!(b.find_and_select(q, false), Some((2, 2)));
        assert!(b.undo());
        b.insert("x");
        assert_ne!(b.revision(), revision);
        assert!(!b.redo());
        assert_eq!(b.find_and_select(q, true), None);
        assert_eq!(b.find_and_select(q, false), None);
        assert!(b.undo());
        assert_eq!(b.find_and_select(q, false), Some((1, 1)));
    }

    #[test]
    fn oversized_queries_are_not_kept() {
        let q = "字".repeat(4096);
        let mut b = Buffer::new(&q);
        assert_eq!(b.find_and_select("字", true), Some((1, 4096)));
        assert_eq!(b.find_and_select(&q, true), Some((1, 1)));
        assert!(b.search.is_none());
        assert_eq!(b.find_and_select("", false), None);
    }
}

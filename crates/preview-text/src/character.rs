//! What a person takes for one character, and how it is seen: what would not be seen, or would have the others seen in another
//! order than they are in, is written out.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::side::goes_right;

/// A character has no more codes than this. Whatever goes on is the next one, or one of them could be a whole file.
const CODES: usize = 32;

/// The characters of a text, one by one.
#[derive(Clone, Debug)]
pub(crate) struct Characters<'a>(pub &'a str);

impl<'a> Iterator for Characters<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        let mut codes = self.0.chars();
        let first = codes.next()?;
        let long = if stands_alone(first) && codes.next().is_none_or(stands_alone) {
            first.len_utf8()
        } else {
            let end = self.0.char_indices().nth(CODES).map(|(at, _)| at);
            let some = &self.0[..end.unwrap_or(self.0.len())];
            some.graphemes(true).next().map_or(some.len(), str::len)
        };
        let (one, rest) = self.0.split_at(long);
        self.0 = rest;
        Some(one)
    }
}

/// Between two of these there is always the end of a character. Not all of them are here, only most of what is written.
/// <https://www.unicode.org/reports/tr29/#Grapheme_Cluster_Boundary_Rules>
fn stands_alone(c: char) -> bool {
    // One language: ranges of characters.
    matches!(c, ' '..='~' | '\t' | 'À'..='ʯ' | 'А'..='я' | 'ぁ'..='ゖ' | 'ァ'..='ヺ' | '、'..='】'
        | '㐀'..='䶿' | '一'..='鿿' | '가'..='힣' | '！'..='～' | '\u{FFFD}')
}

/// Whether it is plain to see that a character ends there: where a line begins or ends, or two stand alone.
pub(crate) fn is_between(text: &str, at: usize) -> bool {
    let Some((before, after)) = text.split_at_checked(at) else {
        return false;
    };
    let (Some(before), Some(after)) = (before.chars().next_back(), after.chars().next()) else {
        return true;
    };
    match (before, after) {
        ('\r', '\n') => false,
        ('\r' | '\n', _) | (_, '\r' | '\n') => true,
        _ => stands_alone(before) && stands_alone(after),
    }
}

/// Writes down one of [`Characters`] as it is to be seen, all in one line. Whether something in it was written out.
pub(crate) fn show(character: &str, to: &mut String) -> bool {
    let first = character.chars().next().unwrap_or_default();
    if stands_alone(first) && character.len() == first.len_utf8() {
        to.push(first);
        return false;
    }
    let is_flag = first == '\u{1F3F4}' && character.ends_with('\u{E007F}');
    let mut written = false;
    let mut before = None;
    let mut codes = character.chars().peekable();
    while let Some(c) = codes.next() {
        let is_needed = match c {
            '\t' => true,
            '\u{200C}' | '\u{200D}' => {
                let joins = before.is_some_and(|b| !is_joiner(b));
                // As in the pictures that are made of several.
                let between = c == '\u{200D}' && codes.peek().is_some_and(|c| !follows(*c));
                joins && (between || has_forms(first))
            }
            _ if selects(c) => before.is_some_and(|b| !selects(b)),
            '\u{E0020}'..='\u{E007F}' => is_flag,
            _ => !is_hidden(c),
        };
        before = Some(c);
        written |= !is_needed;
        match c {
            _ if is_needed => to.push(c),
            // Unicode has a sign for each.
            '\0'..='\x1F' => to.extend(char::from_u32(0x2400 + u32::from(c))),
            '\x7F' => to.push('␡'),
            _ => to.push_str(&format!("[U+{:04X}]", u32::from(c))),
        }
    }
    written
}

/// How long all the characters at the beginning of a text are that are no longer than so many bytes together. If there is none,
/// the first one is.
pub fn whole(text: &str, most: usize) -> usize {
    let mut all = 0;
    for one in Characters(text) {
        if all > 0 && all + one.len() > most {
            break;
        }
        all += one.len();
    }
    all
}

/// A character that is seen as something else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sign {
    /// Where it is in the text, and where what is seen of it is in that.
    pub at: Range<usize>,
    pub shown: Range<usize>,
}

/// Writes down a text as it is to be seen, where each `\n` ends a line. `signs` gets each that was written out: `from` is where
/// the text begins for whoever counts.
pub fn write(text: &str, from: usize, to: &mut String, signs: &mut Vec<Sign>) {
    let mut at = from;
    for one in Characters(text) {
        let (start, shown) = (at, to.len());
        at += one.len();
        if one == "\n" {
            to.push('\n');
        } else if show(one, to) {
            signs.push(Sign {
                at: start..at,
                shown: shown..to.len(),
            });
        }
    }
}

fn is_joiner(c: char) -> bool {
    matches!(c, '\u{200C}' | '\u{200D}')
}

/// Which of the forms of the character before it is meant.
fn selects(c: char) -> bool {
    matches!(c, '\u{FE00}'..='\u{FE0F}' | '\u{180B}'..='\u{180D}' | '\u{180F}' | '\u{E0100}'..='\u{E01EF}')
}

/// Belongs to whatever is before it, so that no joiner is needed for that.
fn follows(c: char) -> bool {
    let after = format!("a{c}");
    let mut one = after.graphemes(true);
    one.next().is_some_and(|one| one.len() == after.len())
}

/// Its letters look different next to each other, which is what the joiners are for there.
fn has_forms(c: char) -> bool {
    matches!(u32::from(c),
        0x0600..=0x0DFF | 0x0F00..=0x109F | 0x1780..=0x18AF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFE
        | 0x10A00..=0x11FFF | 0x1E900..=0x1E95F)
}

/// Nothing is seen of it, or it only does something to the others.
/// <https://www.unicode.org/reports/tr55/>
fn is_hidden(c: char) -> bool {
    c.is_control()
        || turns(c)
        || matches!(c, '\u{AD}' | '\u{34F}' | '\u{180E}' | '\u{200B}' | '\u{2028}' | '\u{2029}'
            | '\u{2060}'..='\u{2064}' | '\u{206A}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}'
            | '\u{1BCA0}'..='\u{1BCA3}' | '\u{1D173}'..='\u{1D17A}' | '\u{E0000}'..='\u{E00FF}')
}

/// Has others go the other way.
fn turns(c: char) -> bool {
    matches!(c, '\u{61C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Is written from the right to the left.
pub(crate) fn is_from_right(c: char) -> bool {
    // Most of what is written comes before all of it.
    c >= '\u{590}'
        && !turns(c)
        && matches!(u32::from(c),
            0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFE | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
}

/// Whether the first letter of a line that goes one way goes from the right.
/// <https://www.unicode.org/reports/tr9/#The_Paragraph_Level>
pub fn begins_right(line: &str) -> bool {
    line.chars().find_map(goes_right).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(text: &str) -> String {
        let mut to = String::new();
        let mut written = false;
        for one in Characters(text) {
            written |= show(one, &mut to);
        }
        assert_eq!(written, to != text, "{text:?}");
        to
    }

    #[test]
    fn the_quick_way_finds_the_same_characters() {
        let texts = [
            "a中\tかé가힣",
            "e\u{301}x 👨‍👩‍👧 🇹🇼🇯🇵 a\u{200D}b",
            "가\u{11A8}각 か\u{3099} नमस्ते क्‍ष \u{600}1",
            "\r\n\0\x7F「」、\u{3000}\u{3001}\u{302A}",
        ];
        for text in texts {
            let all: Vec<_> = Characters(text).collect();
            let theirs: Vec<_> = text.graphemes(true).collect();
            assert_eq!(all, theirs);
        }
        for c in '\0'..=char::MAX {
            if stands_alone(c) {
                let next = format!("{c}{c}a{c}中{c}");
                assert_eq!(next.graphemes(true).count(), 6, "{c:?}");
            }
        }
    }

    #[test]
    fn no_character_is_endless() {
        let text = format!("a{}b", "\u{301}".repeat(70));
        let all: Vec<_> = Characters(&text).map(|c| c.chars().count()).collect();
        assert_eq!(all, [32, 32, 7, 1]);
    }

    #[test]
    fn what_is_hidden_is_written_out() {
        assert_eq!(shown("a\0\x1B\x7F\x0Bb\tc"), "a␀␛␡␋b\tc");
        assert_eq!(shown("\u{85}\u{2028}"), "[U+0085][U+2028]");
        assert_eq!(shown("a\u{202E}b\u{2066}c"), "a[U+202E]b[U+2066]c");
        assert_eq!(shown("x\u{200B}y\u{FEFF}z"), "x[U+200B]y[U+FEFF]z");
        assert_eq!(shown("a\u{200D}b\u{200C}c"), "a[U+200D]b[U+200C]c");
        assert_eq!(shown("\u{FE0F}a\u{E0041}"), "[U+FE0F]a[U+E0041]");
        assert_eq!(shown("a\u{200D}\u{301}b"), "a[U+200D]\u{301}b");
        // More of them than anybody needs.
        assert_eq!(shown("👩\u{200D}\u{200D}👩"), "👩[U+200D][U+200D]👩");
    }

    #[test]
    fn a_text_is_cut_after_a_whole_character() {
        assert_eq!(whole("中文", 5), 3);
        assert_eq!(whole("中文", 6), 6);
        assert_eq!(whole("ae\u{301}x", 2), 1);
        assert_eq!((whole("中", 1), whole("", 1)), (3, 0));
    }

    #[test]
    fn a_text_is_written_line_by_line() {
        let (mut to, mut signs) = (String::from("x"), Vec::new());
        write("a\n\0\u{202E}b\u{200B}", 5, &mut to, &mut signs);
        assert_eq!(to, "xa\n␀[U+202E]b[U+200B]");
        let signs: Vec<_> = signs
            .iter()
            .map(|s| (s.at.clone(), &to[s.shown.clone()]))
            .collect();
        let is = [(7..8, "␀"), (8..11, "[U+202E]"), (12..15, "[U+200B]")];
        assert_eq!(signs, is);
    }

    #[test]
    fn what_makes_a_character_stays() {
        for text in [
            "👨‍👩‍👧‍👦 👩🏽‍💻 ❤️‍🔥 1️⃣",
            "🏴󠁧󠁢󠁥󠁮󠁧󠁿",
            "می‌خواهم ه‍",
            "क्‍ष क्‌ष क्‍",
            "葛󠄀",
            "e\u{301}",
        ] {
            assert_eq!(shown(text), text);
        }
    }

    #[test]
    fn a_line_goes_as_its_first_letter_does() {
        assert!(begins_right("12 (שלום) abc") && begins_right("\u{202A}مرحبا"));
        // A hyphen that has a side, and points that have none.
        assert!(begins_right("\u{5BE}abc") && begins_right("\u{61B}abc"));
        assert!(!begins_right("\u{5B0}abc") && !begins_right("\u{660}abc"));
        assert!(!begins_right("\u{64B}\u{60C}abc") && begins_right("\u{10900}a"));
        assert!(!begins_right("\u{31350}א"));
        assert!(!begins_right("a שלום") && !begins_right("123") && !begins_right("中م"));
    }
}

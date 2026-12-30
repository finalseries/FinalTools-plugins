//! Text that another program, a file or a device decides: names, paths, command lines, titles. It is kept as it came, and
//! shown so that it can neither change what is beside it nor pass for something this program says (SM-REQ-335 to 340).

use std::fmt;

use crate::words;

/// The most that is kept of a name, a path or a command line, in units of UTF-16.
pub const LONG: usize = 32_767;
/// The most that is kept of anything else.
pub const SHORT: usize = 1024;

#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct Outside {
    units: Box<[u16]>,
    is_cut: bool,
}

/// A part of the text as it is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Plain(String),
    /// In the place of a character that cannot be seen or changes how others are. It is drawn unlike any text.
    Mark(u32),
}

impl Outside {
    pub fn new(units: &[u16], most: usize) -> Outside {
        let is_cut = units.len() > most;
        let mut end = units.len().min(most);
        // Not through the middle of a character.
        let is_within = is_cut
            && end > 0
            && (0xd800..0xdc00).contains(&units[end - 1])
            && (0xdc00..0xe000).contains(&units[end]);
        end -= usize::from(is_within);
        Outside {
            units: units[..end].into(),
            is_cut,
        }
    }

    pub fn of(text: &str, most: usize) -> Outside {
        let units: Vec<u16> = text.encode_utf16().collect();
        Outside::new(&units, most)
    }

    /// The same once more, of what was kept of one.
    pub fn again(units: &[u16], is_cut: bool) -> Outside {
        Outside {
            units: units.into(),
            is_cut,
        }
    }

    /// As it came. Only for what is said to use it so, such as the copying of a command line (SM-REQ-339).
    pub fn kept(&self) -> &[u16] {
        &self.units
    }

    pub fn is_cut(&self) -> bool {
        self.is_cut
    }

    /// Nothing is there, which is to be said in this program's own words.
    pub fn is_empty(&self) -> bool {
        self.units.is_empty()
    }

    /// Each character, or half of one, and the number of the mark that is in its place.
    pub fn letters(&self) -> Vec<(char, Option<u32>)> {
        let all: Vec<Result<char, u16>> = char::decode_utf16(self.units.iter().copied())
            .map(|c| c.map_err(|e| e.unpaired_surrogate()))
            .collect();
        let is_space = |at: Option<usize>| {
            let of = at.and_then(|at| all.get(at));
            matches!(of, Some(Ok(' ' | '\u{3000}')))
        };
        let letter = |(at, c): (usize, &Result<char, u16>)| match *c {
            Err(unit) => (char::REPLACEMENT_CHARACTER, Some(unit.into())),
            Ok(c) => {
                let is_edge = at == 0 || at + 1 == all.len();
                let is_one_of_many = is_space(at.checked_sub(1)) || is_space(Some(at + 1));
                let is_lost = is_space(Some(at)) && (is_edge || is_one_of_many);
                (c, (is_lost || is_hidden(c)).then_some(c.into()))
            }
        };
        all.iter().enumerate().map(letter).collect()
    }

    pub fn pieces(&self) -> Vec<Piece> {
        let mut pieces = Vec::new();
        let mut plain = String::new();
        for (c, mark) in self.letters() {
            let Some(mark) = mark else {
                plain.push(c);
                continue;
            };
            if !plain.is_empty() {
                pieces.push(Piece::Plain(std::mem::take(&mut plain)));
            }
            pieces.push(Piece::Mark(mark));
        }
        if !plain.is_empty() {
            pieces.push(Piece::Plain(plain));
        }
        pieces
    }

    /// The text with its marks, in letters.
    pub fn shown(&self) -> String {
        let mut out = String::with_capacity(self.units.len());
        for piece in self.pieces() {
            match piece {
                Piece::Plain(text) => out.push_str(&text),
                Piece::Mark(of) => out.push_str(&mark(of)),
            }
        }
        out
    }

    /// The same but for spaces, which stay whatever is beside them: for a field, where a person types them too.
    pub fn unspaced(&self) -> String {
        let letter = |(c, of): (char, Option<u32>)| match of {
            Some(of) if !matches!(c, ' ' | '\u{3000}') => mark(of),
            _ => c.into(),
        };
        self.letters().into_iter().map(letter).collect()
    }

    /// For a place among this program's own words, such as an error or a question. Letters that are written from the
    /// right stay by themselves there (SM-REQ-337).
    pub fn within(&self) -> String {
        format!("\u{2068}{}\u{2069}", self.shown())
    }

    /// For a screen reader, to which a drawn mark and a written one are the same letters: it is said before the text
    /// whether there are marks in it, or that it only looks like one or like words of this program (SM-REQ-338).
    pub fn spoken(&self) -> String {
        // Of one that was cut to nothing there was something.
        if self.is_empty() && !self.is_cut {
            return words::BLANK.text().to_string();
        }
        let shown = self.shown();
        let (mut marks, mut place, mut has_written) = (Vec::new(), 1, false);
        for piece in self.pieces() {
            match piece {
                Piece::Mark(_) => {
                    marks.push(place.to_string());
                    place += 1;
                }
                Piece::Plain(text) => {
                    has_written |= text.contains("[U+");
                    place += text.chars().count();
                }
            }
        }
        let count = marks.len().to_string();
        let mut out = match marks.len() {
            0 if is_misleading(&shown) => words::OUTSIDE_PLAIN.with(&[&shown]).to_string(),
            0 => shown,
            // Which of them are marks, and which were written so.
            _ if has_written => words::OUTSIDE_MARKED_AT
                .with(&[&count, &marks.join(", "), &shown])
                .to_string(),
            _ => words::OUTSIDE_MARKED.with(&[&count, &shown]).to_string(),
        };
        if self.is_cut {
            out = words::OUTSIDE_CUT.with(&[&out]).to_string();
        }
        out
    }
}

/// Nothing of the text: it may be a command line, and this may end in the log (SM-SAFE-11).
impl fmt::Debug for Outside {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Outside({} units)", self.units.len())
    }
}

pub fn mark(of: u32) -> String {
    format!("[U+{of:04X}]")
}

/// Whether the text could be taken for a state, a number or a mark of this program.
fn is_misleading(text: &str) -> bool {
    let is_number = !text.chars().any(char::is_alphabetic);
    let own = [
        words::UNAVAILABLE,
        words::LOADING,
        words::READING,
        words::NOT_READ,
        words::BLANK,
        words::CUT,
        words::MARK,
        words::PLAIN,
        // These are in the place of a name.
        words::NOT_RUNNING,
        words::NO_PROCESS,
        words::UNSURE_PROCESS,
    ];
    is_number || text.contains("[U+") || own.iter().any(|w| text.contains(w.text().as_str()))
}

/// Whether nobody would see it, or it changes how others are shown. The two spaces that have a width of their own are not
/// among these.
fn is_hidden(c: char) -> bool {
    let n = u32::from(c);
    c.is_control()
        || matches!(c, '\u{2028}' | '\u{2029}')
        || (c.is_whitespace() && !matches!(c, ' ' | '\u{3000}'))
        || IGNORABLE
            .iter()
            .any(|(from, to)| (*from..=*to).contains(&n))
}

/// `Default_Ignorable_Code_Point` of Unicode, DerivedCoreProperties.txt. All that have `Bidi_Control` are among them.
const IGNORABLE: [(u32, u32); 17] = [
    (0x00ad, 0x00ad),
    (0x034f, 0x034f),
    (0x061c, 0x061c),
    (0x115f, 0x1160),
    (0x17b4, 0x17b5),
    (0x180b, 0x180f),
    (0x200b, 0x200f),
    (0x202a, 0x202e),
    (0x2060, 0x206f),
    (0x3164, 0x3164),
    (0xfe00, 0xfe0f),
    (0xfeff, 0xfeff),
    (0xffa0, 0xffa0),
    (0xfff0, 0xfff8),
    (0x1bca0, 0x1bca3),
    (0x1d173, 0x1d17a),
    (0xe0000, 0xe0fff),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(text: &str) -> String {
        Outside::of(text, SHORT).shown()
    }

    /// The samples of the automatic check "外部文字", each with what it has to look like.
    #[test]
    fn samples_are_shown_as_they_are_to_be() {
        for (text, expected) in [
            ("notepad.exe", "notepad.exe"),
            ("a\u{202e}gpj.exe", "a[U+202E]gpj.exe"),
            ("שלום.exe", "שלום.exe"),
            ("title ", "title[U+0020]"),
            (" title", "[U+0020]title"),
            ("one two", "one two"),
            ("one  two", "one[U+0020][U+0020]two"),
            ("一\u{3000}二", "一\u{3000}二"),
            ("一\u{3000}", "一[U+3000]"),
            (" ", "[U+0020]"),
            ("\u{200b}", "[U+200B]"),
            ("in\u{200b}side", "in[U+200B]side"),
            ("", ""),
            ("无法取得", "无法取得"),
            ("[U+202E]", "[U+202E]"),
            (
                "x <b>b</b> [a](https://a.b) %s {0}\r\n&& calc",
                "x <b>b</b> [a](https://a.b) %s {0}[U+000D][U+000A]&& calc",
            ),
            ("tab\tnul\0", "tab[U+0009]nul[U+0000]"),
            ("no\u{a0}break\u{2003}wide", "no[U+00A0]break[U+2003]wide"),
            ("\u{2028}\u{2029}\u{85}", "[U+2028][U+2029][U+0085]"),
            ("\u{e0041}\u{fe0f}", "[U+E0041][U+FE0F]"),
        ] {
            assert_eq!(shown(text), expected);
        }
        let halves = Outside::new(&[0x61, 0xd800, 0x62, 0xdc00], SHORT);
        assert_eq!(halves.shown(), "a[U+D800]b[U+DC00]");
        assert_eq!(halves.kept(), [0x61, 0xd800, 0x62, 0xdc00]);
    }

    #[test]
    fn every_character_that_is_to_be_marked_is_and_no_letter() {
        let is_marked = |c: char| matches!(&Outside::of(&format!("a{c}b"), 9).pieces()[..], [_, Piece::Mark(m), _] if *m == u32::from(c));
        let ignorable = IGNORABLE.iter().flat_map(|(from, to)| *from..=*to);
        let control = (0..=0x1f).chain(0x7f..=0x9f).chain([0x2028, 0x2029]);
        for n in ignorable.chain(control) {
            assert!(is_marked(char::from_u32(n).unwrap()), "{n:x}");
        }
        for c in "aé中文字あ한ع‑–—“”·…😀𠮷 \u{3000}".chars() {
            assert!(!is_marked(c), "{c}");
        }
    }

    #[test]
    fn a_mark_and_a_text_that_looks_like_one_are_told_apart() {
        let (real, written) = (
            Outside::of("\u{202e}", SHORT),
            Outside::of("[U+202E]", SHORT),
        );
        assert_eq!(real.shown(), written.shown());
        assert_eq!(real.pieces(), [Piece::Mark(0x202e)]);
        assert_eq!(written.pieces(), [Piece::Plain("[U+202E]".into())]);
        let all = [
            real.spoken(),
            written.spoken(),
            Outside::of("无法取得", SHORT).spoken(),
            words::UNAVAILABLE.text().to_string(),
            Outside::default().spoken(),
            Outside::of("（空白）", SHORT).spoken(),
            Outside::of(&real.spoken(), SHORT).spoken(),
            Outside::of(&written.spoken(), SHORT).spoken(),
            Outside::of("0", SHORT).spoken(),
            "0".to_owned(),
            // Half a sign is not kept, so that nothing is left.
            Outside::of("\u{1f600}", 1).spoken(),
            // One of each, either way round.
            Outside::of("A\u{202e}B[U+202E]", SHORT).spoken(),
            Outside::of("A[U+202E]B\u{202e}", SHORT).spoken(),
        ];
        for (n, one) in all.iter().enumerate() {
            assert!(!all[..n].contains(one), "{one} is said twice");
        }
        assert_eq!(Outside::of("notepad.exe", SHORT).spoken(), "notepad.exe");
    }

    #[test]
    fn what_is_too_long_is_cut_and_says_so() {
        let of = |n| Outside::of(&"字".repeat(n), SHORT);
        assert!(!of(1024).is_cut());
        assert_eq!(of(1024).kept().len(), 1024);
        assert!(of(1025).is_cut());
        assert_eq!(of(1025).kept(), of(1024).kept());
        assert!(of(1025).spoken().contains(words::CUT.text().as_str()));
        // Not through a character, and the marks do not count.
        let pair = Outside::of(&format!("{}😀", "a".repeat(1023)), SHORT);
        assert_eq!((pair.kept().len(), pair.is_cut()), (1023, true));
        let marks = Outside::of(&"\u{200b}".repeat(1024), SHORT);
        assert!(!marks.is_cut());
        assert_eq!(marks.shown().len(), 1024 * "[U+200B]".len());
        // The longest command line Windows lets anybody start.
        let line = Outside::of(&"x".repeat(LONG - 1), LONG);
        assert_eq!((line.kept().len(), line.is_cut()), (LONG - 1, false));
    }

    #[test]
    fn nothing_of_it_is_in_what_is_written_for_programmers() {
        let text = Outside::of("secret", SHORT);
        assert_eq!(format!("{text:?}"), "Outside(6 units)");
    }
}

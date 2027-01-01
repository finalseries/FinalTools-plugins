//! Whether a file is plain text, by its first bytes.

use safe_read::kind::HEAD;

use crate::encoding::Encoding;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// It begins with the mark of this encoding.
    Marked(Encoding),
    /// Without a mark, but nothing else than UTF-16.
    Wide(Encoding),
    /// In one of the encodings that ASCII is a part of.
    Plain,
    /// UTF-32, which is not shown.
    Utf32,
    /// No text.
    Other,
}

impl Kind {
    /// `head` is the first [`HEAD`] bytes of the file, or all there are; more is not looked at. A character that is cut off by
    /// that counts for nothing.
    pub fn of(head: &[u8]) -> Kind {
        let is_all = head.len() < HEAD;
        let head = &head[..head.len().min(HEAD)];
        if is_marked_utf32(head) {
            return Kind::Utf32;
        }
        if let Some(encoding) = Encoding::of_mark(head) {
            return Kind::Marked(encoding);
        }
        if head.contains(&0) {
            return if let Some(encoding) = wide(head, is_all) {
                Kind::Wide(encoding)
            } else if is_utf32(head) {
                Kind::Utf32
            } else {
                Kind::Other
            };
        }
        let controls = head.iter().filter(|b| is_control(char::from(**b)));
        // Between 0x80 and 0x9F there are halves of characters.
        let controls = controls.filter(|b| b.is_ascii()).count();
        if is_over(controls, 2, head.len()) {
            Kind::Other
        } else {
            Kind::Plain
        }
    }
}

/// But for those that texts have: tabs, ends of lines and pages, and Esc, which colours what a console shows.
fn is_control(c: char) -> bool {
    c.is_control() && !matches!(c, '\t' | '\n' | '\r' | '\x0C' | '\x1B')
}

/// Letters, digits, the marks beside them and what is between words, all of ASCII.
fn is_usual(c: char) -> bool {
    matches!(c, ' '..='~' | '\t' | '\n' | '\r')
}

/// Whether `part` is over so many hundredths of `whole`.
fn is_over(part: usize, hundredths: usize, whole: usize) -> bool {
    part * 100 > hundredths * whole
}

/// How many of the characters are usual, if they are such as a text has: none is 0, few are controls and enough are usual.
fn usual(chars: impl Iterator<Item = Option<char>>) -> Option<(usize, usize)> {
    let (mut all, mut controls, mut usual) = (0, 0, 0);
    for c in chars {
        let c = c.filter(|c| *c != '\0')?;
        all += 1;
        controls += usize::from(is_control(c));
        usual += usize::from(is_usual(c));
    }
    let is_text = all > 0 && !is_over(controls, 2, all) && usual * 100 >= 20 * all;
    is_text.then_some((usual, all))
}

/// The one of the two orders of bytes in which this is UTF-16.
fn wide(head: &[u8], is_all: bool) -> Option<Encoding> {
    let (pairs, rest) = head.as_chunks::<2>();
    if is_all && !rest.is_empty() {
        return None;
    }
    let of = |unit: fn([u8; 2]) -> u16| {
        let mut units: Vec<u16> = pairs.iter().map(|pair| unit(*pair)).collect();
        if !is_all && units.last().is_some_and(|u| (0xD800..0xDC00).contains(u)) {
            units.pop();
        }
        usual(char::decode_utf16(units).map(Result::ok))
    };
    match (of(u16::from_le_bytes), of(u16::from_be_bytes)) {
        // The one with the larger part of them.
        (Some((a, of_a)), Some((b, of_b))) if b * of_a > a * of_b => Some(Encoding::UTF_16BE),
        (Some(_), _) => Some(Encoding::UTF_16LE),
        (None, Some(_)) => Some(Encoding::UTF_16BE),
        (None, None) => None,
    }
}

/// None for what is no character.
fn long(head: &[u8], unit: fn([u8; 4]) -> u32) -> impl Iterator<Item = Option<char>> + '_ {
    let all = head.as_chunks::<4>().0.iter();
    all.map(move |four| char::from_u32(unit(*four)))
}

/// The mark of the one order begins like that of UTF-16. A text in that whose first character is 0 is no UTF-32 behind it.
fn is_marked_utf32(head: &[u8]) -> bool {
    let is_whole = head.len().is_multiple_of(4);
    head.starts_with(&[0, 0, 0xFE, 0xFF])
        || head.starts_with(&[0xFF, 0xFE, 0, 0])
            && is_whole
            && long(head, u32::from_le_bytes).all(|c| c.is_some())
}

fn is_utf32(head: &[u8]) -> bool {
    let is = |unit| usual(long(head, unit)).is_some();
    head.len().is_multiple_of(4) && (is(u32::from_le_bytes) || is(u32::from_be_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn le(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    fn be(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_be_bytes).collect()
    }

    #[test]
    fn up_to_two_in_a_hundred_may_be_controls() {
        let of = |controls: usize, c: u8| {
            let mut head = vec![b'a'; 1_000];
            head[..controls].fill(c);
            Kind::of(&head)
        };
        for c in [1, 0x08, 0x0B, 0x1A, 0x7F] {
            assert_eq!(of(20, c), Kind::Plain, "{c}");
            assert_eq!(of(21, c), Kind::Other, "{c}");
        }
        for c in *b"\t\n\r\x0C\x1B" {
            assert_eq!(of(1_000, c), Kind::Plain, "{c}");
        }
        assert_eq!(of(1, 0), Kind::Other);
        // Halves of characters, in the encodings of one language each.
        assert_eq!(of(1_000, 0x81), Kind::Plain);
        assert_eq!(Kind::of(b""), Kind::Plain);
    }

    #[test]
    fn only_the_beginning_counts() {
        let mut bytes = vec![b'a'; HEAD];
        bytes.extend([0; 500]);
        assert_eq!(Kind::of(&bytes), Kind::Plain);
        bytes[HEAD - 1] = 0;
        assert_eq!(Kind::of(&bytes), Kind::Other);
        // Cut through a character of three bytes, and through one of two units.
        let text = format!("a{}", "中".repeat(HEAD));
        assert_eq!(Kind::of(&text.as_bytes()[..HEAD]), Kind::Plain);
        let text = format!("abc{}", "a😀".repeat(HEAD));
        for (bytes, encoding) in [
            (le(&text), Encoding::UTF_16LE),
            (be(&text), Encoding::UTF_16BE),
        ] {
            for from in [0, 2, 4] {
                assert_eq!(Kind::of(&bytes[from..]), Kind::Wide(encoding), "{from}");
            }
        }
    }

    #[test]
    fn a_mark_says_it_whatever_follows() {
        for (bytes, encoding) in [
            (&b"\xEF\xBB\xBF\0\0\0"[..], Encoding::UTF_8),
            (b"\xFF\xFEa\0\0\0", Encoding::UTF_16LE),
            (b"\xFE\xFF\0a\0\0", Encoding::UTF_16BE),
            (b"\xEF\xBB\xBF", Encoding::UTF_8),
            (b"\xFF\xFE", Encoding::UTF_16LE),
            // Not UTF-32: what follows would be no character there.
            (b"\xFF\xFE\0\0a\0b\0", Encoding::UTF_16LE),
        ] {
            assert_eq!(Kind::of(bytes), Kind::Marked(encoding), "{bytes:?}");
        }
    }

    #[test]
    fn utf_16_is_known_without_a_mark() {
        let registry =
            "Windows Registry Editor Version 5.00\r\n\r\n[HKEY_CURRENT_USER\\Software]\r\n";
        for text in [registry, "a", "[名称]\r\nkey=值", "日志 2026-12-25 😀"] {
            let kinds = [Kind::of(&le(text)), Kind::of(&be(text))];
            let both = [Encoding::UTF_16LE, Encoding::UTF_16BE].map(Kind::Wide);
            assert_eq!(kinds, both, "{text}");
        }
        // A fifth of it is to be usual, exactly.
        assert_eq!(Kind::of(&le("a中文文字")), Kind::Wide(Encoding::UTF_16LE));
        assert_eq!(Kind::of(&le("a中文文字文")), Kind::Other);
        // Half a pair, a 0, half a unit.
        let mut half = le("abcdefgh");
        half.extend(0xD800_u16.to_le_bytes());
        assert_eq!(Kind::of(&half), Kind::Other);
        assert_eq!(Kind::of(&le("abc\0def")), Kind::Other);
        assert_eq!(Kind::of(b"a\0b\0c"), Kind::Other);
        // Two controls in a hundred, those of the second page as well.
        for c in ["\u{1}", "\u{85}"] {
            let text = |n| le(&(c.repeat(n) + &"a".repeat(100 - n)));
            assert_eq!(Kind::of(&text(2)), Kind::Wide(Encoding::UTF_16LE));
            assert_eq!(Kind::of(&text(3)), Kind::Other);
        }
    }

    #[test]
    fn utf_32_is_text_that_is_not_shown() {
        let text = "\u{FEFF}Text 文字 😀\n";
        let le: Vec<u8> = text
            .chars()
            .flat_map(|c| u32::from(c).to_le_bytes())
            .collect();
        let be: Vec<u8> = text
            .chars()
            .flat_map(|c| u32::from(c).to_be_bytes())
            .collect();
        for bytes in [&le[..], &be, &le[4..], &be[4..]] {
            assert_eq!(Kind::of(bytes), Kind::Utf32, "{bytes:?}");
        }
        assert_eq!(Kind::of(&[1, 0, 0, 0, 2, 0, 0, 0]), Kind::Other);
    }

    /// What comes with Windows: programs, sounds, fonts, databases, packed files. A few of them are texts by what they are
    /// made of, but none is to be taken for UTF-16.
    #[test]
    fn nothing_that_is_no_text_is_taken_for_utf_16() {
        const KINDS: [&str; 18] = [
            "exe", "dll", "sys", "wav", "ttf", "ttc", "fon", "cat", "cab", "db", "sdb", "nls",
            "mui", "png", "jpg", "ico", "cur", "tlb",
        ];
        let windows = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let mut seen = std::collections::BTreeMap::<String, usize>::new();
        for folder in [
            "",
            "System32",
            r"System32\drivers",
            "Media",
            "Fonts",
            "Cursors",
            "apppatch",
        ] {
            let Ok(files) = std::fs::read_dir(windows.join(folder)) else {
                continue;
            };
            for path in files.filter_map(|f| Some(f.ok()?.path())) {
                let extension = path
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase();
                let count = seen.entry(extension.clone()).or_default();
                if !KINDS.contains(&&*extension) || *count >= 60 {
                    continue;
                }
                let mut head = Vec::new();
                let read = std::fs::File::open(&path).and_then(|f| {
                    std::io::Read::read_to_end(&mut std::io::Read::take(f, HEAD as u64), &mut head)
                });
                if read.is_ok() && !head.is_empty() {
                    *count += 1;
                    let kind = Kind::of(&head);
                    assert!(
                        !matches!(kind, Kind::Wide(_) | Kind::Marked(_)),
                        "{path:?}: {kind:?}"
                    );
                }
            }
        }
        let files: usize = seen.values().sum();
        assert!(files >= 200, "only {files}: {seen:?}");
    }
}

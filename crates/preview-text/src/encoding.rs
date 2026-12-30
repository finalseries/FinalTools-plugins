//! Which encoding a text is in, and what it says in one.
//! <https://encoding.spec.whatwg.org/>

use encoding_rs as rs;

use crate::guess;
use crate::kind::Kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Encoding(pub(crate) &'static rs::Encoding);

/// How a text is read as long as the person says nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chosen {
    pub encoding: Encoding,
    /// Nothing in the file says so for certain.
    pub guessed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decoded {
    pub text: String,
    /// Some of the bytes mean nothing in this encoding. For each such place there is a U+FFFD.
    pub broken: bool,
}

impl Encoding {
    pub const UTF_8: Encoding = Encoding(rs::UTF_8);
    pub const UTF_16LE: Encoding = Encoding(rs::UTF_16LE);
    pub const UTF_16BE: Encoding = Encoding(rs::UTF_16BE);
    pub const BIG5: Encoding = Encoding(rs::BIG5);
    pub const GB18030: Encoding = Encoding(rs::GB18030);
    pub const SHIFT_JIS: Encoding = Encoding(rs::SHIFT_JIS);
    pub const EUC_KR: Encoding = Encoding(rs::EUC_KR);
    pub const WINDOWS_1252: Encoding = Encoding(rs::WINDOWS_1252);

    /// The one programs without Unicode use on this Windows.
    #[allow(unsafe_code)]
    pub fn of_system() -> Encoding {
        // SAFETY: it takes nothing and gives a number.
        Encoding::of_page(unsafe { windows::Win32::Globalization::GetACP() })
    }

    /// By the number Windows has for it. Where that is UTF-8 there is no older one to be told, and it is taken for Windows-1252.
    /// <https://learn.microsoft.com/en-us/windows/win32/intl/code-page-identifiers>
    fn of_page(page: u32) -> Encoding {
        Encoding(match page {
            874 => rs::WINDOWS_874,
            932 => rs::SHIFT_JIS,
            936 | 54936 => rs::GB18030,
            949 => rs::EUC_KR,
            950 => rs::BIG5,
            1250 => rs::WINDOWS_1250,
            1251 => rs::WINDOWS_1251,
            1253 => rs::WINDOWS_1253,
            1254 => rs::WINDOWS_1254,
            1255 => rs::WINDOWS_1255,
            1256 => rs::WINDOWS_1256,
            1257 => rs::WINDOWS_1257,
            1258 => rs::WINDOWS_1258,
            _ => rs::WINDOWS_1252,
        })
    }

    /// Those one can choose from, that of the `system` among them.
    pub fn all(system: Encoding) -> Vec<Encoding> {
        let mut all = vec![Encoding::UTF_8, Encoding::UTF_16LE, Encoding::UTF_16BE];
        all.extend(guess::candidates(system));
        all
    }

    /// The most likely one for bytes that say nothing of it and are no UTF-8: a few names of files, a line each.
    pub fn likely(bytes: &[u8], system: Encoding) -> Encoding {
        guess::guess(bytes, false, system)
    }

    pub fn name(self) -> &'static str {
        match self.0.name() {
            "UTF-16LE" => "UTF-16 LE",
            "UTF-16BE" => "UTF-16 BE",
            "gb18030" => "GB18030",
            "windows-1252" => "Windows-1252",
            other => other,
        }
    }

    /// What it is called where computers speak of it.
    pub fn label(self) -> &'static str {
        self.0.name()
    }

    pub fn of_label(label: &[u8]) -> Option<Encoding> {
        rs::Encoding::for_label_no_replacement(label).map(Encoding)
    }

    pub(crate) fn mark(self) -> &'static [u8] {
        match self.0.name() {
            "UTF-8" => b"\xEF\xBB\xBF",
            "UTF-16LE" => b"\xFF\xFE",
            "UTF-16BE" => b"\xFE\xFF",
            _ => b"",
        }
    }

    /// The one whose mark is in front.
    pub fn of_mark(bytes: &[u8]) -> Option<Encoding> {
        [Encoding::UTF_8, Encoding::UTF_16LE, Encoding::UTF_16BE]
            .into_iter()
            .find(|e| bytes.starts_with(e.mark()))
    }

    /// What the bytes say in this encoding, without its mark. `is_cut`: there is more in the file than these, so that the last
    /// character may be cut off, and is left out then.
    pub fn decode(self, bytes: &[u8], is_cut: bool) -> Decoded {
        let bytes = bytes.strip_prefix(self.mark()).unwrap_or(bytes);
        let mut decoder = self.0.new_decoder_without_bom_handling();
        let most = decoder.max_utf8_buffer_length(bytes.len());
        // As much as all bytes may come to, so that one go is enough. What is not written to takes no memory.
        let mut text = String::with_capacity(most.unwrap_or(0));
        let (_, _, broken) = decoder.decode_to_string(bytes, &mut text, !is_cut);
        text.shrink_to_fit();
        Decoded { text, broken }
    }
}

impl Chosen {
    /// For what was read of a file, from its beginning. `is_cut` is as in [`Encoding::decode`].
    pub fn of(bytes: &[u8], is_cut: bool, system: Encoding) -> Chosen {
        let sure = |encoding| Chosen {
            encoding,
            guessed: false,
        };
        let guess = |encoding| Chosen {
            encoding,
            guessed: true,
        };
        match Kind::of(bytes) {
            Kind::Marked(encoding) => return sure(encoding),
            Kind::Wide(encoding) => return guess(encoding),
            _ => {}
        }
        let whole = if is_cut { without_half(bytes) } else { bytes };
        if std::str::from_utf8(whole).is_ok() {
            sure(Encoding::UTF_8)
        } else if is_mostly_utf8(whole) {
            guess(Encoding::UTF_8)
        } else {
            guess(guess::guess(bytes, is_cut, system))
        }
    }
}

/// Without the beginning of a character of UTF-8 at the end, if there is one.
fn without_half(bytes: &[u8]) -> &[u8] {
    for back in 1..=bytes.len().min(3) {
        let (before, last) = bytes.split_at(bytes.len() - back);
        if matches!(last[0], 0x80..=0xBF) {
            continue;
        }
        // Not when nothing that follows could make it a character.
        let is_half = std::str::from_utf8(last).is_err_and(|e| e.error_len().is_none());
        return if is_half { before } else { bytes };
    }
    bytes
}

/// Such as a log somebody wrote a few other bytes into: at least ten characters that nothing but UTF-8 has, and ten for each
/// place that is broken.
fn is_mostly_utf8(bytes: &[u8]) -> bool {
    // Each broken place costs at least one byte and needs ten good characters of at least two bytes each.
    let max_bad = bytes.len() / 21;
    let (mut good, mut bad) = (0, 0);
    for chunk in bytes.utf8_chunks() {
        good += chunk.valid().bytes().filter(|b| *b >= 0xC0).count();
        bad += usize::from(!chunk.invalid().is_empty());
        if bad > max_bad {
            return false;
        }
    }
    good >= 10 && good >= 10 * bad
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(bytes: &[u8]) -> (&'static str, bool) {
        let chosen = Chosen::of(bytes, false, Encoding::BIG5);
        (chosen.encoding.name(), chosen.guessed)
    }

    fn decoded(encoding: Encoding, bytes: &[u8], is_cut: bool) -> (String, bool) {
        let Decoded { text, broken } = encoding.decode(bytes, is_cut);
        (text, broken)
    }

    #[test]
    fn a_mark_is_no_part_of_the_text() {
        for (bytes, name) in [
            (&b"\xEF\xBB\xBFa\r\n"[..], "UTF-8"),
            (b"\xFF\xFEa\0\r\0\n\0", "UTF-16 LE"),
            (b"\xFE\xFF\0a\0\r\0\n", "UTF-16 BE"),
        ] {
            assert_eq!(of(bytes), (name, false));
            let encoding = Encoding::of_mark(bytes).unwrap();
            assert_eq!(decoded(encoding, bytes, false), ("a\r\n".into(), false));
            assert_eq!(decoded(encoding, encoding.mark(), false).0, "");
        }
        // Only the one in front.
        let twice = "\u{FEFF}\u{FEFF}a";
        assert_eq!(
            decoded(Encoding::UTF_8, twice.as_bytes(), false).0,
            "\u{FEFF}a"
        );
    }

    #[test]
    fn utf_8_is_certain_and_utf_16_without_a_mark_is_not() {
        assert_eq!(of(b"ascii"), ("UTF-8", false));
        assert_eq!(of("中".as_bytes()), ("UTF-8", false));
        assert_eq!(of(b"a\0b\0"), ("UTF-16 LE", true));
        assert_eq!(of(b"\0a\0b"), ("UTF-16 BE", true));
    }

    #[test]
    fn a_character_that_is_cut_off_is_no_damage() {
        let text = "é中😀";
        for end in 1..=text.len() {
            let bytes = &text.as_bytes()[..end];
            let whole: String = text
                .char_indices()
                .take_while(|(at, c)| at + c.len_utf8() <= end)
                .map(|(_, c)| c)
                .collect();
            let chosen = Chosen::of(bytes, true, Encoding::BIG5);
            assert_eq!(chosen.encoding, Encoding::UTF_8, "{end}");
            assert!(!chosen.guessed);
            assert_eq!(
                decoded(Encoding::UTF_8, bytes, true),
                (whole.clone(), false)
            );
            let is_whole = whole.len() == end;
            assert_eq!(decoded(Encoding::UTF_8, bytes, false).1, !is_whole);
        }
        for (encoding, bytes, text) in [
            (Encoding::BIG5, &b"\xA4\xA4\xA4"[..], "中"),
            (Encoding::GB18030, b"\xD6\xD0\x81\x30\x81", "中"),
            (Encoding::UTF_16LE, b"a\0\x3D\xD8", "a"),
            (Encoding::UTF_16LE, b"a\0b", "a"),
        ] {
            assert_eq!(decoded(encoding, bytes, true), (text.into(), false));
            assert!(decoded(encoding, bytes, false).1);
        }
    }

    #[test]
    fn what_no_character_begins_with_is_not_taken_for_a_half() {
        for end in [&b"\xE0\x80"[..], b"\xED\xA0", b"\xF4\x90", b"\xC0", b"\xFF"] {
            let bytes = [b"ascii ", end].concat();
            assert!(Encoding::UTF_8.decode(&bytes, true).broken, "{end:X?}");
            let chosen = Chosen::of(&bytes, true, Encoding::BIG5);
            assert!(chosen.guessed, "{end:X?}");
        }
    }

    #[test]
    fn a_half_at_the_end_is_nothing_against_an_encoding() {
        // "一國", of which the last byte is not there.
        let bytes = b"\xA4\x40\xB0";
        let chosen = Chosen::of(bytes, true, Encoding::BIG5);
        assert_eq!(chosen.encoding, Encoding::BIG5);
        assert_eq!(decoded(chosen.encoding, bytes, true), ("一".into(), false));
    }

    #[test]
    fn what_means_nothing_is_seen_and_the_rest_stays() {
        let bytes = b"a\xFFb\xC3(\xE4\xB8\xADc";
        let (text, broken) = decoded(Encoding::UTF_8, bytes, false);
        assert_eq!((&*text, broken), ("a\u{FFFD}b\u{FFFD}(中c", true));
        // One that somebody wrote is no damage.
        let written = "a\u{FFFD}";
        assert!(!decoded(Encoding::UTF_8, written.as_bytes(), false).1);
    }

    #[test]
    fn a_few_broken_bytes_do_not_make_it_another_encoding() {
        let text = |good: usize, bad: usize| {
            let mut bytes = "中".repeat(good).into_bytes();
            for _ in 0..bad {
                bytes.extend(b" \xFF");
            }
            Chosen::of(&bytes, false, Encoding::BIG5)
        };
        let utf8 = |good, bad| {
            let chosen = text(good, bad);
            assert!(chosen.guessed);
            chosen.encoding == Encoding::UTF_8
        };
        assert!(utf8(10, 1) && !utf8(9, 1));
        assert!(utf8(50, 5) && !utf8(49, 5));
        // The bytes are at the end, and a character is cut off behind them.
        let mut bytes = "中".repeat(10).into_bytes();
        bytes.extend(b"\xFF\xE4\xB8");
        let chosen = Chosen::of(&bytes, true, Encoding::BIG5);
        assert_eq!((chosen.encoding, chosen.guessed), (Encoding::UTF_8, true));
    }

    #[test]
    fn damage_at_the_start_can_still_leave_just_enough_utf_8() {
        let mut bytes = vec![0xFF, 0xFF];
        bytes.extend("é".repeat(20).as_bytes());
        // Exactly 21 bytes per broken place, with all the good characters still to come.
        assert!(is_mostly_utf8(&bytes));
        bytes.extend(b"\xF0\x9F\x98");
        assert!(is_mostly_utf8(without_half(&bytes)));
        assert!(!is_mostly_utf8(&bytes));
    }

    #[test]
    fn mostly_utf8_agrees_with_counting_the_whole_text() {
        for damage in [&b"\xFF"[..], b"\xE4\xB8", b"\xF0\x9F\x98"] {
            let mut bytes = damage.to_vec();
            bytes.extend("é中😀a".repeat(4).as_bytes());
            bytes.extend(damage);
            bytes.extend("é".repeat(10).as_bytes());
            for end in 0..=bytes.len() {
                let prefix = &bytes[..end];
                let (mut good, mut bad) = (0, 0);
                for chunk in prefix.utf8_chunks() {
                    good += chunk.valid().chars().filter(|c| !c.is_ascii()).count();
                    bad += usize::from(!chunk.invalid().is_empty());
                }
                assert_eq!(is_mostly_utf8(prefix), good >= 10 && good >= 10 * bad);
            }
        }
    }

    #[test]
    fn one_can_choose_each_once() {
        let names = |system| -> Vec<_> {
            let all = Encoding::all(system).into_iter();
            all.map(Encoding::name).collect()
        };
        let all = names(Encoding::BIG5);
        assert_eq!(
            all,
            [
                "UTF-8",
                "UTF-16 LE",
                "UTF-16 BE",
                "Big5",
                "GB18030",
                "Shift_JIS",
                "EUC-KR",
                "Windows-1252"
            ]
        );
        let russian = names(Encoding::of_page(1251));
        assert_eq!((russian.len(), russian[3]), (9, "windows-1251"));
        assert_eq!(Encoding::of_page(65001), Encoding::WINDOWS_1252);
        assert_eq!(Encoding::of_page(936), Encoding::GB18030);
        Encoding::of_system();
    }
}

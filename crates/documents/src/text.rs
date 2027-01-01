//! The bytes of a text file to text and back: its encoding and the ends of its lines are kept.

use std::borrow::Cow;

use encoding_rs::{Encoding, BIG5, GB18030, GBK};
use lang::tr;

use crate::md::matches;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    Utf8,
    /// UTF-8 with its mark in front.
    Marked,
    Utf16Le,
    Utf16Be,
    /// What Chinese Windows wrote before UTF-8.
    Old(&'static Encoding),
}

impl Code {
    pub fn name(self) -> &'static str {
        match self {
            Code::Utf8 => "UTF-8",
            Code::Marked => "UTF-8 BOM",
            Code::Utf16Le => "UTF-16 LE",
            Code::Utf16Be => "UTF-16 BE",
            Code::Old(code) if code == BIG5 => "Big5",
            Code::Old(code) if code == GB18030 => "GB18030",
            Code::Old(_) => "GBK",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Lf,
    CrLf,
    Cr,
}

impl End {
    fn text(self) -> &'static str {
        match self {
            End::Lf => "\n",
            End::CrLf => "\r\n",
            End::Cr => "\r",
        }
    }
}

/// How a file is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Form {
    pub code: Code,
    /// The end most lines have.
    pub end: End,
    /// Some lines have another.
    pub mixed: bool,
}

impl Form {
    pub fn name(&self) -> String {
        let end = match self.end {
            _ if self.mixed => tr!("混合换行", "Mixed line endings"),
            End::Lf => "LF",
            End::CrLf => "CRLF",
            End::Cr => "CR",
        };
        format!("{} · {end}", self.code.name())
    }
}

#[derive(Debug)]
pub struct Text {
    /// Its lines end in `\n`.
    pub text: String,
    pub form: Form,
    /// Written back unchanged it would not be the same bytes.
    pub damaged: bool,
}

/// The text of a file; none when it is no text.
pub fn read(bytes: &[u8]) -> Option<Text> {
    let (code, raw) = decode(bytes, chinese())?;
    let damaged = match code {
        Code::Utf8 => false,
        // from_utf8_lossy only allocates when it replaces invalid bytes.
        Code::Marked => matches!(raw, Cow::Owned(_)),
        _ => encode(&raw, code).as_deref() != Ok(bytes),
    };
    let (text, ends) = if raw.as_bytes().contains(&b'\r') {
        lines(&raw)
    } else {
        // With no CR the text is ready and LF wins even if there are no ends.
        (raw.into_owned(), Vec::new())
    };
    let count = |end| ends.iter().filter(|e| **e == end).count();
    let kinds = [End::Lf, End::CrLf, End::Cr].map(|end| (count(end), end));
    // The first of those with the most.
    let most = kinds
        .iter()
        .rev()
        .max_by_key(|k| k.0)
        .map_or(End::Lf, |k| k.1);
    let form = Form {
        code,
        end: most,
        mixed: count(most) < ends.len(),
    };
    Some(Text {
        text,
        form,
        damaged,
    })
}

/// The bytes of `text`. `before` is what the file held, for one whose lines end in different ways. The error is the first
/// character its encoding does not have.
pub fn write(text: &str, form: &Form, before: Option<&[u8]>) -> Result<Vec<u8>, char> {
    let kept = before.filter(|_| form.mixed);
    if let Some((_, raw)) = kept.and_then(|b| decode(b, chinese())) {
        let (old, ends) = lines(&raw);
        let old: Vec<_> = old.split('\n').collect();
        let new: Vec<_> = text.split('\n').collect();
        let mut own = vec![form.end; new.len()];
        for (a, b) in matches(&old, &new) {
            if let Some(end) = ends.get(a) {
                own[b] = *end;
            }
        }
        // Two ends around an empty line must not become one.
        for i in 1..new.len().saturating_sub(1) {
            if new[i].is_empty() && (own[i - 1], own[i]) == (End::Cr, End::Lf) {
                own[i] = End::CrLf;
            }
        }
        let mut out = String::with_capacity(text.len());
        for (i, line) in new.iter().enumerate() {
            out.push_str(line);
            if i + 1 < new.len() {
                out.push_str(own[i].text());
            }
        }
        return encode(&out, form.code);
    }
    match form.end {
        End::Lf => encode(text, form.code),
        end => encode(&text.replace('\n', end.text()), form.code),
    }
}

/// Text with `\n` at the end of each line, and what was there.
fn lines(raw: &str) -> (String, Vec<End>) {
    let mut text = String::with_capacity(raw.len());
    let mut ends = Vec::new();
    let mut rest = raw;
    while let Some(at) = rest.find(['\r', '\n']) {
        text.push_str(&rest[..at]);
        text.push('\n');
        let end = if rest[at..].starts_with("\r\n") {
            End::CrLf
        } else if rest[at..].starts_with('\n') {
            End::Lf
        } else {
            End::Cr
        };
        ends.push(end);
        rest = &rest[at + end.text().len()..];
    }
    text.push_str(rest);
    (text, ends)
}

/// The old Chinese encodings, the one of this Windows first.
fn chinese() -> [&'static Encoding; 2] {
    #[cfg(windows)]
    // SAFETY: it takes nothing and gives a number.
    let page = unsafe { windows::Win32::Globalization::GetACP() };
    #[cfg(not(windows))]
    let page = 936;
    if page == 950 {
        [BIG5, GB18030]
    } else {
        [GB18030, BIG5]
    }
}

/// Of the two encodings the one whose usual characters the bytes are, as most bytes mean something in both.
fn more_like(bytes: &[u8]) -> Option<&'static Encoding> {
    let (mut simplified, mut traditional) = (0, 0);
    let mut at = 0;
    while at + 1 < bytes.len() {
        let (a, b) = (bytes[at], bytes[at + 1]);
        if a < 0x80 {
            at += 1;
            continue;
        }
        // The 3755 and the 5401 characters used most, and the marks beside them.
        simplified += i32::from(b >= 0xA1 && matches!(a, 0xA1 | 0xA3 | 0xB0..=0xD7));
        traditional += i32::from(matches!(
            (a, b),
            (0xA1 | 0xA4..=0xC6, 0x40..=0x7E | 0xA1..=0xFE)
        ));
        at += 2;
    }
    match simplified.cmp(&traditional) {
        std::cmp::Ordering::Greater => Some(GB18030),
        std::cmp::Ordering::Less => Some(BIG5),
        std::cmp::Ordering::Equal => None,
    }
}

fn decode<'a>(bytes: &'a [u8], old: [&'static Encoding; 2]) -> Option<(Code, Cow<'a, str>)> {
    let wide = |bytes: &[u8], one: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes
            .chunks(2)
            .map(|c| one([c[0], *c.get(1).unwrap_or(&0)]))
            .collect();
        Cow::Owned(String::from_utf16_lossy(&units))
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => {
            return Some((Code::Marked, String::from_utf8_lossy(rest)))
        }
        [0xFF, 0xFE, rest @ ..] => return Some((Code::Utf16Le, wide(rest, u16::from_le_bytes))),
        [0xFE, 0xFF, rest @ ..] => return Some((Code::Utf16Be, wide(rest, u16::from_be_bytes))),
        _ => {}
    }
    if bytes.contains(&0) {
        return None;
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Some((Code::Utf8, text.into()));
    }
    let old = match more_like(bytes) {
        Some(first) if first != old[0] => [old[1], old[0]],
        _ => old,
    };
    for code in old {
        if let Some(text) = code.decode_without_bom_handling_and_without_replacement(bytes) {
            // Read they are the same. Written, only the larger one has all characters, which others may not know.
            let small = code == GB18030 && {
                let (same, _, missing) = GBK.encode(&text);
                !missing && *same == *bytes
            };
            return Some((Code::Old(if small { GBK } else { code }), text));
        }
    }
    // Text with a few bad bytes is still worth a look; anything else is not text.
    let (text, _) = old[0].decode_without_bom_handling(bytes);
    let bad = text
        .chars()
        .filter(|c| *c == '\u{FFFD}' || c.is_control() && !c.is_whitespace());
    let code = if old[0] == GB18030 { GBK } else { old[0] };
    (bad.count() * 50 < text.chars().count()).then_some((Code::Old(code), text))
}

fn encode(text: &str, code: Code) -> Result<Vec<u8>, char> {
    let wide = |mark: [u8; 2], one: fn(u16) -> [u8; 2]| {
        let units = text.encode_utf16().flat_map(one);
        mark.into_iter().chain(units).collect()
    };
    Ok(match code {
        Code::Utf8 => text.into(),
        Code::Marked => [&[0xEF, 0xBB, 0xBF], text.as_bytes()].concat(),
        Code::Utf16Le => wide([0xFF, 0xFE], u16::to_le_bytes),
        Code::Utf16Be => wide([0xFE, 0xFF], u16::to_be_bytes),
        Code::Old(code) => {
            let (bytes, _, missing) = code.encode(text);
            if missing {
                let lost = |c: &char| code.encode(c.encode_utf8(&mut [0; 4])).2;
                return Err(text.chars().find(lost).unwrap_or('?'));
            }
            bytes.into()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_comes_back_as_it_was() {
        let gbk = GB18030.encode("简体中文的一段文字，够长。\r\n第二行\r\n").0;
        let big5 = BIG5.encode("繁體中文的一段文字，夠長。\n").0;
        let wide: Vec<u8> = "\u{feff}中文\r\na"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        for bytes in [
            &b""[..],
            b"a\nb\r\nc\rd",
            b"\xEF\xBB\xBFa\r\n",
            "中文\n\n".as_bytes(),
            &big5,
            &gbk,
            &wide,
            b"\xFE\xFF\x00a\x00\n",
        ] {
            let text = read(bytes).unwrap();
            assert!(!text.damaged, "{bytes:?}");
            assert!(!text.text.contains('\r'));
            assert_eq!(write(&text.text, &text.form, Some(bytes)).unwrap(), bytes);
        }
        for old in [[BIG5, GB18030], [GB18030, BIG5]] {
            assert_eq!(decode(&big5, old).unwrap().0, Code::Old(BIG5));
            assert_eq!(decode(&gbk, old).unwrap().0, Code::Old(GBK));
        }
        let text = read(&gbk).unwrap();
        assert_eq!(text.form.end, End::CrLf);
        assert_eq!(write("字😀", &text.form, Some(&gbk)), Err('😀'));
        let large = GB18030.encode("简体中文的一段文字，够长😀").0;
        let text = read(&large).unwrap();
        assert_eq!((text.form.code, text.damaged), (Code::Old(GB18030), false));
        assert_eq!(write(&text.text, &text.form, None).unwrap(), *large);
    }

    #[test]
    fn line_end_ties_prefer_lf_then_crlf() {
        for (raw, end, mixed) in [
            ("a", End::Lf, false),
            ("\n\n\n", End::Lf, false),
            ("\r\n\r\n", End::CrLf, false),
            ("\r\r", End::Cr, false),
            ("a\rb\r\nc\n", End::Lf, true),
            ("a\rb\r\n", End::CrLf, true),
            ("a\nb\rc\r", End::Cr, true),
        ] {
            let text = read(raw.as_bytes()).unwrap();
            assert_eq!((text.form.end, text.form.mixed), (end, mixed), "{raw:?}");
            assert_eq!(
                write(&text.text, &text.form, Some(raw.as_bytes())).unwrap(),
                raw.as_bytes()
            );
        }
    }

    #[test]
    fn marked_utf8_can_contain_nul_and_a_real_replacement_character() {
        let raw = "\u{feff}a\0\u{fffd}\n";
        let text = read(raw.as_bytes()).unwrap();
        assert_eq!(text.form.code, Code::Marked);
        assert_eq!(text.text, "a\0\u{fffd}\n");
        assert!(!text.damaged);
        assert_eq!(write(&text.text, &text.form, None).unwrap(), raw.as_bytes());
        assert!(read(text.text.as_bytes()).is_none());
    }

    #[test]
    fn a_new_line_ends_as_most_do_and_the_others_keep_their_own() {
        let bytes = b"a\nb\r\nc\r\nd\n\r\n";
        let text = read(bytes).unwrap();
        assert!(text.form.mixed);
        let new = text.text.replace("b\n", "b\nx\n");
        assert_eq!(
            write(&new, &text.form, Some(bytes)).unwrap(),
            b"a\nb\r\nx\r\nc\r\nd\n\r\n"
        );
        // An empty line between the two halves of an end.
        let bytes = b"a\rb\nc\n";
        let text = read(bytes).unwrap();
        let new = write("a\n\nc\n", &text.form, Some(bytes)).unwrap();
        assert_eq!(read(&new).unwrap().text, "a\n\nc\n", "{new:?}");
    }

    #[test]
    fn what_is_no_text_is_not_opened() {
        assert!(read(b"\x89PNG\r\n\x1a\n\0\0\0").is_none());
        let form = Form {
            code: Code::Old(BIG5),
            end: End::Lf,
            mixed: false,
        };
        assert_eq!(write("字😀", &form, None), Err('😀'));
        // An odd number of bytes is not UTF-16.
        assert!(read(b"\xFF\xFEa\0b").unwrap().damaged);
    }
}

//! Which processes a person looks for (SM-REQ-425 to 428). What is typed is only text: there is no syntax, and nothing
//! hangs on the language of Windows.

use super::Entry;
use crate::metrics::details::About;
use crate::metrics::outside::{Outside, Piece};
use crate::source::Shown;

/// The most that may be looked for, in units of UTF-16 (SM-EDGE-401).
pub const MOST: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    text: String,
    pid: Option<u32>,
    with_commands: bool,
}

/// By what a process was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Own,
    /// By nothing but its command line, which is not shown in the list.
    Command,
}

/// Only the letters of English have two forms here: those of others have other ones in other languages.
fn lower(text: &str) -> String {
    text.to_ascii_lowercase()
}

impl Query {
    /// None when there is nothing to look for.
    pub fn new(text: &str, with_commands: bool) -> Option<Query> {
        let text = text.trim_matches([' ', '\u{3000}']);
        let is_number = text.bytes().all(|b| b.is_ascii_digit());
        (!text.is_empty()).then(|| Query {
            text: lower(text),
            pid: if is_number { text.parse().ok() } else { None },
            with_commands,
        })
    }

    pub fn find(&self, of: &Entry) -> Option<Hit> {
        let is = |text: Shown<&Outside>| text.value().is_some_and(|text| self.is_in(text));
        let claims = match &of.about {
            Shown::Value(about) => match &**about {
                About::Said(claims) => Some(claims),
                _ => None,
            },
            _ => None,
        };
        let is_own = self.pid == Some(of.id().pid)
            || self.is_in(&of.of.name)
            || is(of.text(|d| &d.path))
            || is(of.of.title.as_ref())
            || claims.is_some_and(|c| is(c.description.as_ref()) || is(c.company.as_ref()));
        if is_own {
            return Some(Hit::Own);
        }
        (self.with_commands && is(of.text(|d| &d.command))).then_some(Hit::Command)
    }

    /// It is a number, and that one.
    pub(crate) fn is_number(&self, of: Option<u32>) -> bool {
        of.is_some() && self.pid == of
    }

    /// As it came, as it is shown, as it would be when it is pasted, or without what cannot be seen (SM-REQ-427).
    pub(crate) fn is_in(&self, of: &Outside) -> bool {
        let raw = lower(&String::from_utf16_lossy(of.kept()));
        if raw.contains(&self.text) {
            return true;
        }
        let pieces = of.pieces();
        if !pieces.iter().any(|p| matches!(p, Piece::Mark(_))) {
            return false;
        }
        let bare = pieces.iter().map(|piece| match piece {
            Piece::Plain(text) => text.as_str(),
            Piece::Mark(_) => "",
        });
        let bare: String = bare.collect();
        [of.shown(), of.unspaced(), bare]
            .iter()
            .any(|text| lower(text).contains(&self.text))
    }
}

/// What is pasted, as it goes into the field: each character that cannot be seen becomes its mark, and one end of a line
/// at the end is left out. Whether it was (SM-EDGE-402).
pub fn pasted(text: &str) -> (String, bool) {
    let ends = ["\r\n", "\n", "\r"];
    let without = ends.iter().find_map(|end| text.strip_suffix(end));
    let units: Vec<u16> = without.unwrap_or(text).encode_utf16().collect();
    (
        Outside::new(&units, usize::MAX).unspaced(),
        without.is_some(),
    )
}

#[cfg(test)]
mod tests {
    use super::super::tests::{details, entry, outside};
    use super::*;
    use crate::metrics::program::Claims;
    use crate::source::Lack;
    use std::sync::Arc;

    fn find(of: &Entry, text: &str) -> Option<Hit> {
        Query::new(text, false).and_then(|q| q.find(of))
    }

    #[test]
    fn a_part_of_any_of_the_five_is_enough() {
        let mut of = entry(41, "Editor.exe", 0);
        of.of.title = Shown::Value(outside("Notes * [draft]"));
        of.about = Shown::Value(Arc::new(About::Said(Claims {
            description: Shown::Value(outside("Writes things")),
            company: Shown::Value(outside("Firma \u{130}stanbul")),
            version: Shown::Value(outside("7.7")),
            icon: Shown::Unavailable(Lack::NotProvided),
        })));
        for text in [
            "editor",
            "EDITOR.EXE",
            "  editor  ",
            r"c:\apps\ed",
            "* [d",
            "[draft]",
            "THINGS",
            "\u{130}stanbul",
            "41",
        ] {
            assert_eq!(find(&of, text), Some(Hit::Own), "{text}");
        }
        for text in [
            "edit*",
            "4",
            "410",
            "7.7",
            "somebody",
            "--run",
            "i\u{307}stanbul",
            ".",
        ] {
            let is = text == ".";
            assert_eq!(find(&of, text).is_some(), is, "{text}");
        }
        assert!(Query::new("  ", true).is_none());
    }

    #[test]
    fn what_cannot_be_seen_is_found_three_ways() {
        let of = entry(1, "svc\u{200b}host.exe", 0);
        for text in [
            "svchost",
            "svc\u{200b}host",
            "[U+200B]",
            "c[u+200b]h",
            "SVCHOST.exe",
        ] {
            assert_eq!(find(&of, text), Some(Hit::Own), "{text}");
        }
        assert_eq!(find(&of, "[U+200C]"), None);
        let spaced = entry(1, "a  b.exe", 0);
        assert!(find(&spaced, "a  b").is_some() && find(&spaced, "a[U+0020]").is_some());
        let both = "a  b\u{200b}c.exe";
        assert!(find(&entry(1, both, 0), &pasted(both).0).is_some());
    }

    #[test]
    fn a_command_line_counts_only_when_it_is_to() {
        let mut of = entry(1, "a.exe", 0);
        details(&mut of, |d| {
            d.command = Shown::Value(outside("a.exe --secret"))
        });
        assert_eq!(find(&of, "secret"), None);
        let with = |text| Query::new(text, true).unwrap().find(&of);
        assert_eq!(with("SECRET"), Some(Hit::Command));
        assert_eq!(with("a.exe"), Some(Hit::Own));
        details(&mut of, |d| d.command = Shown::Unavailable(Lack::Denied));
        assert_eq!(Query::new("denied", true).unwrap().find(&of), None);
    }

    #[test]
    fn what_is_pasted_keeps_all_but_the_last_end_of_a_line() {
        assert_eq!(pasted("a\nb\r\n"), ("a[U+000A]b".into(), true));
        assert_eq!(pasted("a\r\nb"), ("a[U+000D][U+000A]b".into(), false));
        assert_eq!(pasted("a\n\n"), ("a[U+000A]".into(), true));
        assert_eq!(pasted("x\u{202e}y"), ("x[U+202E]y".into(), false));
        // Spaces are what they are: they are typed as well.
        assert_eq!(pasted(" a  b "), (" a  b ".into(), false));
        assert_eq!(pasted(""), (String::new(), false));
    }
}

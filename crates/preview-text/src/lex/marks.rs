//! HTML, XML, and PHP, which is written into the former.

use std::cell::LazyCell;

use super::{code, is_letter, lines, words, At, Class, Lang};

pub(super) fn marks(at: &mut At, lang: Lang) {
    let whole = at.bytes.len();
    let php = (lang == Lang::Php).then(|| words::of(Lang::Php));
    let (script, style) = (LazyCell::new(|| words::of(Lang::Js)), "</style");
    // A script PHP writes into has no colours: both at once is too much.
    let mut mixed = 0;
    while let Some(open) = memchr::memchr(b'<', &at.bytes[at.at..]) {
        at.at += open;
        let start = at.at;
        if let Some(rules) = php.as_ref().filter(|_| at.is("<?php") || at.is("<?=")) {
            at.at += if at.is("<?=") { 3 } else { 5 };
            at.mark(start, Class::Word);
            code::code(at, whole, rules);
            let end = at.at;
            at.at = (end + 2).min(whole);
            at.mark(end, Class::Word);
        } else if at.is("<!--") {
            at.at = at.past("-->", start + 4, whole);
            at.mark(start, Class::Note);
        } else if at.is("<![CDATA[") {
            at.at = at.past("]]>", start, whole);
            at.mark(start, Class::Text);
        } else if at.is("<!") || at.is("<?") {
            at.at = at.past(">", start, whole);
            at.mark(start, Class::Note);
        } else if is_letter(at.peek(1)) || at.peek(1) == b'/' {
            let inside = tag(at, lang == Lang::Xml);
            let is_php = lang == Lang::Php;
            if let Some(close) = inside.filter(|_| lang != Lang::Xml && start >= mixed) {
                // Whatever is in it, it ends where the tag does.
                let end = ending(at, close);
                if is_php && memchr::memmem::find(&at.bytes[at.at..end], b"<?").is_some() {
                    mixed = end;
                    continue;
                }
                if close == style {
                    lines::styles(at, end, false);
                } else {
                    code::code(at, end, &script);
                }
                at.at = end;
            }
        } else {
            at.at += 1;
        }
    }
    at.at = whole;
}

/// What ends it, if another language is in it.
fn tag(at: &mut At, is_xml: bool) -> Option<&'static str> {
    let whole = at.bytes.len();
    let start = at.at;
    let is_name = |b: u8| is_letter(b) || matches!(b, b'-' | b':' | b'.');
    at.at += if at.peek(1) == b'/' { 2 } else { 1 };
    let name = at.at;
    at.skip(is_name, whole);
    let name = at.text[name..at.at].to_ascii_lowercase();
    let mut inside = match name.as_str() {
        "script" => Some("</script"),
        "style" => Some("</style"),
        _ => None,
    };
    if at.bytes[start + 1] == b'/' {
        inside = None;
    }
    at.mark(start, Class::Name);
    while at.at < whole {
        let from = at.at;
        match at.byte() {
            b'>' => {
                at.at += 1;
                at.mark(from, Class::Name);
                return inside;
            }
            // Where one begins again, this one has no end.
            b'<' => return None,
            b'/' if at.peek(1) == b'>' => {
                at.at += 2;
                at.mark(from, Class::Name);
                return None;
            }
            quote @ (b'"' | b'\'') => {
                at.at = at.past(if quote == b'"' { "\"" } else { "'" }, from + 1, whole);
                at.mark(from, Class::Text);
            }
            b if is_name(b) => {
                at.skip(is_name, whole);
                if !is_xml && &at.text[from..at.at] == "type" && at.is("=\"application/") {
                    // Data for a script, or something else that is none.
                    inside = None;
                }
                at.mark(from, Class::Word);
            }
            _ => at.at += 1,
        }
    }
    None
}

/// Where the tag comes that ends it.
fn ending(at: &At, close: &str) -> usize {
    let rest = &at.bytes[at.at..];
    let mut from = 0;
    while let Some(n) = memchr::memmem::find(&rest[from..], b"</") {
        let there = &rest[from + n..];
        let is = there.get(..close.len());
        if is.is_some_and(|is| is.eq_ignore_ascii_case(close.as_bytes())) {
            return at.at + from + n;
        }
        from += n + 2;
    }
    at.bytes.len()
}

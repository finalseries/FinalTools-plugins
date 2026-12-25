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
            let inside = tag(at);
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
fn tag(at: &mut At) -> Option<&'static str> {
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
                if name == "script" && at.text[from..at.at].eq_ignore_ascii_case("type") {
                    inside = inside.filter(|_| is_script(value(at)));
                }
                at.mark(from, Class::Word);
            }
            _ => at.at += 1,
        }
    }
    None
}

/// What the attribute is that ends here.
fn value<'a>(at: &At<'a>) -> &'a str {
    let rest = at.text[at.at..].trim_ascii_start();
    let Some(rest) = rest.strip_prefix('=').map(str::trim_ascii_start) else {
        return "";
    };
    let end = match rest.as_bytes().first() {
        Some(b'"') => rest[1..].find('"').map(|n| 1..n + 1),
        Some(b'\'') => rest[1..].find('\'').map(|n| 1..n + 1),
        _ => {
            let ends = |c: char| c.is_ascii_whitespace() || c == '>';
            rest.find(ends).map(|n| 0..n)
        }
    };
    end.map_or("", |range| &rest[range])
}

/// Whether what a script says it is has it run, and is no data for another.
/// <https://mimesniff.spec.whatwg.org/#javascript-mime-type>
fn is_script(kind: &str) -> bool {
    let kind = kind.split(';').next().unwrap_or_default().trim();
    let kind = kind.to_ascii_lowercase();
    const SCRIPTS: [&str; 18] = [
        "",
        "module",
        "application/ecmascript",
        "application/javascript",
        "application/x-ecmascript",
        "application/x-javascript",
        "text/ecmascript",
        "text/javascript",
        "text/javascript1.0",
        "text/javascript1.1",
        "text/javascript1.2",
        "text/javascript1.3",
        "text/javascript1.4",
        "text/javascript1.5",
        "text/jscript",
        "text/livescript",
        "text/x-ecmascript",
        "text/x-javascript",
    ];
    // What others turn into one, whichever way they write it.
    let kind = kind.as_str();
    let other = kind
        .strip_prefix("text/")
        .or_else(|| kind.strip_prefix("application/"));
    let other = other.map(|name| name.strip_prefix("x-").unwrap_or(name));
    SCRIPTS.contains(&kind) || matches!(other, Some("babel" | "jsx" | "typescript" | "tsx"))
}

/// Where the tag comes that ends it.
fn ending(at: &At, close: &str) -> usize {
    let rest = &at.bytes[at.at..];
    let mut from = 0;
    while let Some(n) = memchr::memmem::find(&rest[from..], b"</") {
        let there = &rest[from + n..];
        let is = there.split_at_checked(close.len());
        // And not another one whose name begins the same.
        let ends = |b: Option<&u8>| b.is_none_or(|b| b.is_ascii_whitespace() || b"/>".contains(b));
        if is.is_some_and(|(is, next)| {
            is.eq_ignore_ascii_case(close.as_bytes()) && ends(next.first())
        }) {
            return at.at + from + n;
        }
        from += n + 2;
    }
    at.bytes.len()
}

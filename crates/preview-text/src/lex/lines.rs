//! What is written line by line, each with a way of its own; and styles.

use std::collections::HashMap;

use super::words::Escape;
use super::{is_letter, is_space, At, Class};

/// Past the end of what is between two of these, or to the end of the line.
fn quoted(at: &mut At, end: usize, escape: Escape) {
    let quote = at.byte();
    at.at += 1;
    while at.at < end {
        let b = at.byte();
        at.at += if escape == Escape::By(b) { 2 } else { 1 };
        if b == quote {
            break;
        }
    }
    at.at = at.at.min(end);
}

/// A number and nothing else.
fn is_number(word: &str) -> bool {
    let word = word.trim_start_matches(['-', '+', '.']);
    let is_digit = word.as_bytes().first().is_some_and(u8::is_ascii_digit);
    is_digit
        && word
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || b"_.xobXe+-:".contains(&b))
}

pub(super) fn styles(at: &mut At, end: usize, is_scss: bool) {
    let mut deep = 0_usize;
    // Where a property may stand.
    let mut is_first = true;
    while at.at < end {
        let (start, b) = (at.at, at.byte());
        let is_name = |b: u8| is_letter(b) || b == b'-';
        match b {
            b'/' if at.peek(1) == b'*' => {
                at.at = at.past("*/", start + 2, end);
                at.mark(start, Class::Note);
                continue;
            }
            b'/' if is_scss && at.peek(1) == b'/' => {
                at.at = at.line_end(end);
                at.mark(start, Class::Note);
                continue;
            }
            b' ' | b'\t' | b'\r' | b'\n' => {
                at.at += 1;
                continue;
            }
            b'"' | b'\'' => {
                quoted(at, at.line_end(end), Escape::By(b'\\'));
                at.mark(start, Class::Text);
            }
            b'@' | b'!' => {
                at.at += 1;
                at.skip(is_name, end);
                at.mark(start, Class::Word);
            }
            b'$' => {
                at.at += 1;
                at.skip(is_name, end);
                at.mark(start, Class::Name);
            }
            b'#' if deep > 0 && at.peek(1).is_ascii_hexdigit() && !is_first => {
                at.at += 1;
                at.skip(is_letter, end);
                at.mark(start, Class::Number);
            }
            _ if b.is_ascii_digit() || b == b'.' && at.peek(1).is_ascii_digit() => {
                at.skip(|b| is_letter(b) || matches!(b, b'.' | b'%'), end);
                at.mark(start, Class::Number);
            }
            _ if is_name(b) => {
                at.skip(is_name, end);
                let word = at.at;
                at.skip(is_space, end);
                let ends = matches!(at.peek(1), b' ' | b'\t' | b'\r' | b'\n');
                let is_property = at.byte() == b':' && at.at < end && (ends || !is_scss);
                at.at = word;
                if is_first && deep > 0 && is_property {
                    at.mark(start, Class::Name);
                }
            }
            _ => {
                at.at += 1;
                match b {
                    b'{' => deep += 1,
                    b'}' => deep = deep.saturating_sub(1),
                    _ => {}
                }
                is_first = matches!(b, b'{' | b'}' | b';');
                continue;
            }
        }
        is_first = false;
    }
}

pub(super) fn yaml(at: &mut At) {
    while at.at < at.bytes.len() {
        let end = at.line_end(at.bytes.len());
        // What has to be before a key: `-`, and spaces.
        loop {
            at.skip(is_space, end);
            let is_item = matches!(at.byte(), b'-' | b'?') && at.at < end;
            if !is_item || !(is_space(at.peek(1)) || at.at + 1 == end) {
                break;
            }
            at.at += 1;
        }
        let line = &at.text[at.at..end];
        if matches!(line, "---" | "...") || line.starts_with('%') {
            let start = std::mem::replace(&mut at.at, end);
            at.mark(start, Class::Word);
        }
        let mut is_key = true;
        while at.at < end {
            let (start, b) = (at.at, at.byte());
            let after_space = start == 0 || at.bytes[start - 1].is_ascii_whitespace();
            match b {
                b'#' if after_space => {
                    at.at = end;
                    at.mark(start, Class::Note);
                }
                b'"' | b'\'' => {
                    let escape = if b == b'"' {
                        Escape::By(b'\\')
                    } else {
                        Escape::None
                    };
                    quoted(at, end, escape);
                    let class = if is_key && colon(at, end) {
                        Class::Name
                    } else {
                        Class::Text
                    };
                    at.mark(start, class);
                    is_key = false;
                }
                b'&' | b'*' | b'!' if after_space => {
                    at.at += 1;
                    at.skip(|b| !b.is_ascii_whitespace(), end);
                    at.mark(start, Class::Word);
                }
                b'{' | b'[' | b',' => {
                    at.at += 1;
                    is_key = true;
                }
                _ if is_space(b) || matches!(b, b'}' | b']') => at.at += 1,
                _ => {
                    plain(at, end);
                    let word = at.text[start..at.at].trim_end();
                    let last = start + word.len();
                    if is_key && colon(at, end) {
                        at.mark_to(start, last, Class::Name);
                    } else if is_number(word) {
                        at.mark_to(start, last, Class::Number);
                    } else if matches!(
                        word.to_ascii_lowercase().as_str(),
                        "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "~"
                    ) {
                        at.mark_to(start, last, Class::Word);
                    }
                    // The rest is what it is.
                    is_key = false;
                    if at.at == start {
                        at.at += 1;
                    }
                }
            }
        }
        at.next_line();
    }
}

/// A `:` that ends a key is next.
fn colon(at: &At, end: usize) -> bool {
    let rest = at.bytes[at.at..end].trim_ascii_start();
    rest.first() == Some(&b':') && rest.get(1).is_none_or(|b| is_space(*b))
}

/// Past a value without quotes, or a key.
fn plain(at: &mut At, end: usize) {
    while at.at < end {
        let next = at.peek(1);
        let ends = match at.byte() {
            b':' => at.at + 1 == end || is_space(next),
            b' ' | b'\t' => next == b'#',
            b',' | b']' | b'}' => at.at + 1 == end || is_space(next) || !is_letter(next),
            _ => false,
        };
        if ends {
            return;
        }
        at.at += 1;
    }
}

pub(super) fn ini(at: &mut At) {
    while at.at < at.bytes.len() {
        let end = at.line_end(at.bytes.len());
        at.skip(is_space, end);
        let start = at.at;
        let line = &at.text[start..end];
        match line.bytes().next() {
            Some(b';' | b'#') => at.mark_to(start, end, Class::Note),
            Some(b'[') => at.mark_to(start, end, Class::Name),
            _ => {
                if let Some(n) = line.find(['=', ':']) {
                    at.mark_to(start, start + line[..n].trim_end().len(), Class::Name);
                    let value = line[n + 1..].trim();
                    let from = end - line[n + 1..].trim_start().len();
                    let class = match value.as_bytes().first() {
                        Some(b'"' | b'\'') => Some(Class::Text),
                        _ if is_number(value) => Some(Class::Number),
                        _ => {
                            let known = ["true", "false", "yes", "no", "on", "off"];
                            let is = known.iter().any(|w| value.eq_ignore_ascii_case(w));
                            is.then_some(Class::Word)
                        }
                    };
                    if let Some(class) = class {
                        at.mark_to(from, from + value.len(), class);
                    }
                }
            }
        }
        at.next_line();
    }
}

#[rustfmt::skip]
const BAT: &[&str] = &[
    "assoc", "call", "cd", "chdir", "choice", "cls", "copy", "defined", "del", "dir", "do", "echo", "else", "endlocal",
    "equ", "erase", "errorlevel", "exist", "exit", "for", "geq", "goto", "gtr", "if", "in", "leq", "lss", "md", "mkdir",
    "move", "neq", "not", "path", "pause", "popd", "pushd", "rd", "ren", "rename", "rmdir", "set", "setlocal", "shift",
    "start", "title", "type", "ver", "xcopy",
];

pub(super) fn bat(at: &mut At) {
    while at.at < at.bytes.len() {
        let end = at.line_end(at.bytes.len());
        at.skip(|b| is_space(b) || b == b'@', end);
        let start = at.at;
        let is_remark = at.is("::") || at.is_any_case("rem") && !is_letter(at.peek(3));
        if is_remark || at.byte() == b':' {
            at.mark_to(
                start,
                end,
                if is_remark { Class::Note } else { Class::Name },
            );
            at.at = end;
        }
        while at.at < end {
            let (start, b) = (at.at, at.byte());
            match b {
                b'"' => {
                    quoted(at, end, Escape::None);
                    at.mark(start, Class::Text);
                }
                b'%' | b'!' => {
                    at.at += 1;
                    if matches!(at.byte(), b'~' | b'0'..=b'9') {
                        // `%1`, `%~dp0`.
                        at.skip(|b| b == b'~' || b.is_ascii_alphabetic(), end);
                        at.skip(|b| b.is_ascii_digit(), (at.at + 1).min(end));
                    } else {
                        // `%%i`, `%NAME%`.
                        at.skip(|c| c == b, end);
                        at.skip(|b| is_letter(b) || matches!(b, b'~' | b':' | b'='), end);
                        if at.byte() == b && at.at < end {
                            at.at += 1;
                        }
                    }
                    if at.at > start + 1 {
                        at.mark(start, Class::Name);
                    }
                }
                _ if is_letter(b) => {
                    at.skip(is_letter, end);
                    let word = &at.text[start..at.at];
                    let is_word = BAT.iter().any(|w| w.eq_ignore_ascii_case(word));
                    if word.bytes().all(|b| b.is_ascii_digit()) {
                        at.mark(start, Class::Number);
                    } else if is_word {
                        at.mark(start, Class::Word);
                    }
                }
                _ => at.at += 1,
            }
        }
        at.next_line();
    }
}

pub(super) fn diff(at: &mut At) {
    // What is before the first part is about the files.
    let mut is_head = true;
    while at.at < at.bytes.len() {
        let start = at.at;
        let end = at.line_end(at.bytes.len());
        let line = &at.bytes[start..end];
        at.next_line();
        let names = line.starts_with(b"--- ") && at.is("+++ ");
        if names || line.starts_with(b"diff ") {
            is_head = true;
        }
        let class = match line.first() {
            _ if line.starts_with(b"@@") => {
                is_head = false;
                Some(Class::Word)
            }
            _ if is_head => Some(Class::Name),
            Some(b'+' | b'>') => Some(Class::Text),
            Some(b'-' | b'<') => Some(Class::Gone),
            Some(b'\\') => Some(Class::Note),
            _ => None,
        };
        if let Some(class) = class {
            at.mark_to(start, end, class);
        }
    }
}

pub(super) fn markdown(at: &mut At) {
    let whole = at.bytes.len();
    // What ends the code that began.
    let mut fence: Option<(u8, usize)> = None;
    while at.at < whole {
        let (first, end) = (at.at, at.line_end(whole));
        at.skip(is_space, end);
        let start = at.at;
        let b = at.byte();
        let same = at.bytes[start..end].iter().take_while(|c| **c == b).count();
        let is_fence = matches!(b, b'`' | b'~') && same >= 3;
        if let Some((sign, long)) = fence {
            at.mark_to(first, end, Class::Text);
            let is_end = at.bytes[start + same..end].trim_ascii().is_empty();
            if is_fence && b == sign && same >= long && is_end {
                fence = None;
            }
        } else if is_fence {
            fence = Some((b, same));
            at.mark_to(start, end, Class::Text);
        } else if b == b'#' && same <= 6 && (start + same == end || is_space(at.peek(same))) {
            at.mark_to(start, end, Class::Name);
        } else if b == b'>' {
            at.mark_to(start, end, Class::Note);
        } else {
            let digits = at.bytes[start..end]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            let is_item = matches!(b, b'-' | b'*' | b'+') && is_space(at.peek(1));
            let is_counted = digits > 0 && matches!(at.peek(digits), b'.' | b')');
            if is_item || is_counted && is_space(at.peek(digits + 1)) {
                at.at += if is_item { 1 } else { digits + 1 };
                at.at = at.at.min(end);
                at.mark(start, Class::Word);
            }
            if in_line(at, end) {
                continue;
            }
        }
        at.at = end;
        at.next_line();
    }
}

/// Where in a line, that begins at `first`, there are some of these signs together, and past the next that are as many. The
/// first of them may be written with a `\\` before it, and then it may be the others that count.
fn runs(line: &[u8], first: usize) -> Vec<(usize, Option<usize>)> {
    let mut runs = Vec::new();
    // For so many, where the next ones end, from the end on.
    let mut next = HashMap::new();
    let mut n = line.len();
    while let Some(last) = memchr::memrchr(b'`', &line[..n]) {
        let end = last + 1;
        let before = line[..end].iter().rev().take_while(|b| **b == b'`');
        let long = before.count();
        n = end - long;
        let closed = |long: usize| next.get(&long).copied();
        if long > 1 && line[..n].ends_with(b"\\") {
            runs.push((first + n + 1, closed(long - 1)));
        }
        runs.push((first + n, closed(long)));
        next.insert(long, first + end);
    }
    runs.reverse();
    runs
}

/// Code and comments in a line. Whether a comment went on beyond it.
fn in_line(at: &mut At, end: usize) -> bool {
    let runs = runs(&at.bytes[at.at..end], at.at);
    let mut runs = runs.iter().peekable();
    while at.at < end {
        let start = at.at;
        match at.byte() {
            b'\\' => at.at = (start + 2).min(end),
            b'`' => {
                at.skip(|b| b == b'`', end);
                while runs.next_if(|(from, _)| *from < start).is_some() {}
                // Without an end it is only that sign.
                if let Some((_, Some(past))) = runs.next_if(|(from, _)| *from == start) {
                    at.at = *past;
                    at.mark(start, Class::Text);
                }
            }
            b'<' if at.is("<!--") => {
                at.at = at.past("-->", start + 4, at.bytes.len());
                at.mark(start, Class::Note);
                if at.at > end {
                    return true;
                }
            }
            _ => at.at += 1,
        }
    }
    false
}

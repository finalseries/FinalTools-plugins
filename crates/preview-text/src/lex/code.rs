//! Languages with words, strings and comments.

use super::words::{Escape, Quote, Rules};
use super::{is_letter, is_space, At, Class, Lang};

/// A pattern is no longer than this, or it is none.
const PATTERN: usize = 1_000;
/// A text that ends with a word of its own is looked for so many times in vain, and then no more.
const VAIN: usize = 8;

struct Code<'r> {
    rules: &'r Rules,
    end: usize,
    /// Nothing but spaces is before it in its line.
    is_first: bool,
    /// What was last is worth something, so that `/` divides it.
    is_value: bool,
    /// Of the `${` that are open in a string of JavaScript, how many `{` are open in each.
    open: Vec<usize>,
    /// The next line begins a text that ends with this word.
    until: Option<String>,
    vain: usize,
}

/// Goes on to `end`, or where PHP says that it ends.
pub(super) fn code(at: &mut At, end: usize, rules: &Rules) {
    let mut code = Code {
        rules,
        end,
        is_first: true,
        is_value: false,
        open: Vec::new(),
        until: None,
        vain: 0,
    };
    while at.at < end && !(rules.lang == Some(Lang::Php) && at.is("?>")) {
        code.next(at);
    }
}

impl Code<'_> {
    fn is(&self, lang: Lang) -> bool {
        self.rules.lang == Some(lang)
    }

    fn next(&mut self, at: &mut At) {
        let (start, b) = (at.at, at.byte());
        if matches!(b, b'\n' | b'\r') {
            at.at += 1;
            self.is_first = true;
            if b == b'\n' {
                self.text_until(at);
            }
            return;
        }
        if is_space(b) {
            at.at += 1;
            return;
        }
        let is_first = std::mem::take(&mut self.is_first);
        if self.comment(at, is_first) {
            return;
        }
        let was_value = std::mem::take(&mut self.is_value);
        if is_first && self.line(at) {
            return;
        }
        if self.string(at) {
            self.is_value = true;
        } else if b.is_ascii_digit() || b == b'.' && at.peek(1).is_ascii_digit() {
            self.number(at);
            at.mark(start, Class::Number);
            self.is_value = true;
        } else if is_letter(b) || self.is_own(at) {
            self.word(at);
        } else if b == b'/' && self.rules.patterns && !was_value && self.pattern(at) {
            at.mark(start, Class::Text);
            self.is_value = true;
        } else {
            self.is_value = matches!(b, b')' | b']' | b'}');
            at.at += 1;
            match (b, self.open.last_mut()) {
                (b'{', Some(open)) => *open += 1,
                (b'}', Some(0)) => {
                    self.open.pop();
                    self.template(at, at.at);
                }
                (b'}', Some(open)) => *open -= 1,
                _ => {}
            }
        }
        // Whatever is no letter by itself may be a part of one.
        at.at = at.text.ceil_char_boundary(at.at);
    }

    fn comment(&mut self, at: &mut At, is_first: bool) -> bool {
        let start = at.at;
        if self.is(Lang::Ruby) && is_first && at.is("=begin") {
            at.at = at.past("\n=end", start, self.end);
        } else if self.is(Lang::Lua) && at.is("--[") && self.long(at, 2) {
        } else if let Some((open, close)) = self.rules.block.filter(|(open, _)| at.is(open)) {
            at.at += open.len();
            let mut deep = 1;
            while deep > 0 && at.at < self.end {
                if at.is(close) {
                    (deep, at.at) = (deep - 1, at.at + close.len());
                } else if self.rules.nests && at.is(open) {
                    (deep, at.at) = (deep + 1, at.at + open.len());
                } else {
                    at.at += 1;
                }
            }
            at.at = at.at.min(self.end);
        } else if self.rules.line.iter().any(|line| at.is(line)) {
            let before = start.checked_sub(1).map_or(b' ', |n| at.bytes[n]);
            if self.is(Lang::Sh) && !matches!(before, b' ' | b'\t' | b'\r' | b'\n' | b';' | b'(') {
                return false;
            }
            // PHP has its attributes begin like that.
            if self.is(Lang::Php) && at.is("#[") {
                return false;
            }
            let end = at.line_end(self.end);
            at.at = end;
            if self.is(Lang::Php) {
                let last = at.past("?>", start, end);
                at.at = if at.bytes[..last].ends_with(b"?>") {
                    last - 2
                } else {
                    last
                };
            }
        } else {
            return false;
        }
        at.mark(start, Class::Note);
        true
    }

    /// What is only at the beginning of a line.
    fn line(&mut self, at: &mut At) -> bool {
        let start = at.at;
        match (self.rules.lang, at.byte()) {
            (Some(Lang::C | Lang::Cs), b'#') => {
                at.at += 1;
                at.skip(is_space, self.end);
                let word = at.at;
                at.skip(is_letter, self.end);
                let is_include = &at.text[word..at.at] == "include";
                at.mark(start, Class::Word);
                at.skip(is_space, self.end);
                if is_include && at.byte() == b'<' {
                    let from = at.at;
                    at.at = at.past(">", from, at.line_end(self.end));
                    at.mark(from, Class::Text);
                }
                true
            }
            (Some(Lang::Toml), b'[') => {
                at.at = at.line_end(self.end);
                if let Some(comment) = memchr::memchr(b'#', &at.bytes[start..at.at]) {
                    at.at = start + comment;
                }
                at.mark(start, Class::Name);
                true
            }
            (Some(Lang::Toml), b) if is_letter(b) => {
                let end = at.line_end(self.end);
                at.skip(
                    |b| is_letter(b) || matches!(b, b'-' | b'.' | b' ' | b'\t'),
                    end,
                );
                let is_key = at.byte() == b'=' && at.at < end;
                if is_key {
                    at.mark(start, Class::Name);
                } else {
                    at.at = start;
                }
                is_key
            }
            _ => false,
        }
    }

    fn string(&mut self, at: &mut At) -> bool {
        let start = at.at;
        let is_long = match self.rules.lang {
            Some(Lang::Js | Lang::Ts) if at.byte() == b'`' => {
                at.at += 1;
                self.template(at, start);
                return true;
            }
            Some(Lang::Lua) => at.byte() == b'[' && self.long(at, 0),
            Some(Lang::Rust) => self.rust(at),
            Some(Lang::C) => self.raw_c(at),
            Some(Lang::Sh | Lang::Ruby | Lang::Php) if at.is("<<") => {
                self.begin_text(at);
                false
            }
            _ => false,
        };
        if is_long {
            return true;
        }
        let prefix = if self.is(Lang::Python) {
            let letters = at.bytes[start..].iter().take(3);
            let letters = letters.take_while(|b| b"rRbBfFuUtT".contains(b)).count();
            letters * usize::from(matches!(at.peek(letters), b'"' | b'\''))
        } else {
            0
        };
        at.at += prefix;
        let quote = self.rules.quotes.iter().find(|q| at.is(q.open)).copied();
        let Some(quote) = quote else {
            at.at = start;
            return false;
        };
        self.quoted(at, quote);
        let end = at.at;
        let class = match self.rules.key {
            Some(key) => {
                at.skip(is_space, self.end);
                let is_key = at.byte() == key && at.at < self.end;
                if is_key {
                    Class::Name
                } else {
                    Class::Text
                }
            }
            None => Class::Text,
        };
        at.mark_to(start, end, class);
        true
    }

    /// Past the end of what begins here.
    fn quoted(&self, at: &mut At, quote: Quote) {
        at.at += quote.open.len();
        let end = if quote.many {
            self.end
        } else {
            at.line_end(self.end)
        };
        let last = quote.close.as_bytes()[0];
        while at.at < end {
            let b = at.byte();
            if b == last && at.is(quote.close) {
                at.at += quote.close.len();
                if quote.escape == Escape::Twice && at.is(quote.close) {
                    at.at += quote.close.len();
                    continue;
                }
                break;
            }
            at.at += if quote.escape == Escape::By(b) { 2 } else { 1 };
        }
        at.at = at.at.min(end);
    }

    /// The rest of a string of JavaScript, up to its end or to code in it.
    fn template(&mut self, at: &mut At, start: usize) {
        while at.at < self.end {
            match at.byte() {
                b'\\' => at.at += 2,
                b'`' => {
                    at.at += 1;
                    self.is_value = true;
                    break;
                }
                b'$' if at.peek(1) == b'{' => {
                    at.mark(start, Class::Text);
                    at.at += 2;
                    self.open.push(0);
                    self.is_value = false;
                    return;
                }
                _ => at.at += 1,
            }
        }
        at.at = at.at.min(self.end);
        at.mark(start, Class::Text);
    }

    /// `[==[` to `]==]`, after so many bytes that belong to it.
    fn long(&self, at: &mut At, before: usize) -> bool {
        let start = at.at;
        let rest = &at.bytes[start + before + 1..self.end.max(start + before + 1)];
        let equals = rest.iter().take_while(|b| **b == b'=').count();
        if rest.get(equals) != Some(&b'[') {
            return false;
        }
        let close = format!("]{}]", "=".repeat(equals));
        at.at = at.past(&close, start + before + equals + 2, self.end);
        if before == 0 {
            at.mark(start, Class::Text);
        }
        true
    }

    /// What Rust has with a letter before it, and what is a character or a lifetime.
    fn rust(&self, at: &mut At) -> bool {
        let start = at.at;
        if at.byte() == b'\'' || at.is("b'") {
            let quote = start + usize::from(at.byte() == b'b');
            let mut rest = at.text[quote + 1..self.end].chars();
            let first = rest.next();
            if first == Some('\\') || first.is_some() && rest.next() == Some('\'') {
                let line = at.line_end(self.end);
                at.at = quote + 1;
                while at.at < line && at.byte() != b'\'' {
                    at.at += if at.byte() == b'\\' { 2 } else { 1 };
                }
                at.at = (at.at + 1).min(line);
                at.mark(start, Class::Text);
            } else {
                at.at = quote + 1;
                at.skip(is_letter, self.end);
                at.mark(start, Class::Name);
            }
            return true;
        }
        let letters = ["br", "cr", "r"].into_iter().find(|l| at.is(l));
        if let Some(letters) = letters {
            let rest = &at.bytes[start + letters.len()..self.end];
            let signs = rest.iter().take_while(|b| **b == b'#').count();
            if rest.get(signs) == Some(&b'"') {
                let close = format!("\"{}", "#".repeat(signs));
                at.at = at.past(&close, start + letters.len() + signs + 1, self.end);
                at.mark(start, Class::Text);
                return true;
            }
        }
        if at.is("b\"") || at.is("c\"") {
            at.at += 1;
            self.quoted(at, self.rules.quotes[0]);
            at.mark(start, Class::Text);
            return true;
        }
        false
    }

    /// `R"x( … )x"`.
    fn raw_c(&self, at: &mut At) -> bool {
        let start = at.at;
        if !at.is("R\"") {
            return false;
        }
        let rest = &at.bytes[start + 2..self.end];
        let Some(long) = rest.iter().take(17).position(|b| *b == b'(') else {
            return false;
        };
        let close = [b")", &rest[..long], b"\""].concat();
        let from = &rest[long..];
        let found = memchr::memmem::find(from, &close);
        let end = found.map_or(self.end, |n| start + 2 + long + n + close.len());
        at.at = end;
        at.mark(start, Class::Text);
        true
    }

    /// Reads what a text that begins in the next line ends with.
    fn begin_text(&mut self, at: &mut At) {
        let line = at.line_end(self.end);
        let rest = &at.text[at.at..line];
        let rest = match self.rules.lang {
            Some(Lang::Php) => rest.strip_prefix("<<<"),
            Some(Lang::Ruby) => rest
                .strip_prefix("<<~")
                .or_else(|| rest.strip_prefix("<<-")),
            _ if rest.starts_with("<<<") => None,
            _ => rest
                .strip_prefix("<<")
                .map(|r| r.strip_prefix('-').unwrap_or(r)),
        };
        let Some(rest) = rest else {
            return;
        };
        let rest = rest.trim_start_matches([' ', '\'', '"', '\\']);
        let long = rest.bytes().take_while(|b| is_letter(*b)).count();
        if long > 0 && !rest.as_bytes()[0].is_ascii_digit() {
            self.until = Some(rest[..long].into());
        }
    }

    fn text_until(&mut self, at: &mut At) {
        let Some(word) = self.until.take().filter(|_| self.vain < VAIN) else {
            return;
        };
        let start = at.at;
        while at.at < self.end {
            let line = at.line_end(self.end);
            let end = at.bytes[at.at..line].trim_ascii();
            let rest = end.strip_prefix(word.as_bytes());
            if rest.is_some_and(|rest| rest.first().is_none_or(|b| b";,)".contains(b))) {
                at.mark(start, Class::Text);
                return;
            }
            at.at = line;
            at.next_line();
        }
        // It was no such text.
        (at.at, self.vain) = (start, self.vain + 1);
    }

    fn number(&self, at: &mut At) {
        while at.at < self.end {
            let (b, next) = (at.byte(), at.peek(1));
            let goes_on = match b {
                b'.' => next.is_ascii_digit(),
                b'\'' => self.is(Lang::C) && next.is_ascii_hexdigit(),
                b'e' | b'E' if matches!(next, b'+' | b'-') => {
                    at.at += 1;
                    true
                }
                _ => is_letter(b),
            };
            if !goes_on {
                break;
            }
            at.at += 1;
        }
        at.at = at.at.min(self.end);
    }

    /// A sign that makes a name one of the language's own, or a word that begins with one.
    fn is_own(&self, at: &At) -> bool {
        let next = at.peek(1);
        let is_name = is_letter(next) || matches!(next, b'{' | b'@') && at.byte() != b'@';
        self.rules.sigils.contains(&at.byte()) && is_name
            || self.is(Lang::PowerShell) && at.byte() == b'-' && next.is_ascii_alphabetic()
    }

    fn word(&mut self, at: &mut At) {
        let start = at.at;
        let is_own = self.rules.sigils.contains(&at.byte());
        at.at += 1;
        if is_own && at.byte() == b'{' {
            at.at = at.past("}", start, at.line_end(self.end));
        } else {
            at.skip(|b| b == b'@' && is_own, self.end);
            at.skip(is_letter, self.end);
        }
        // Such as `Get-Item`, `data.frame` and `defined?`.
        let joins = match self.rules.lang {
            Some(Lang::PowerShell) if !is_own => b'-',
            Some(Lang::R) => b'.',
            _ => 0,
        };
        while joins != 0 && at.byte() == joins && is_letter(at.peek(1)) && at.at < self.end {
            at.at += 1;
            at.skip(is_letter, self.end);
        }
        if self.is(Lang::Ruby) && matches!(at.byte(), b'?' | b'!') && at.peek(1) != b'=' {
            at.at += 1;
        }
        at.at = at.at.min(self.end);
        let word = &at.text[start..at.at];
        // Of something, whatever that is called.
        let is_part =
            start > 0 && at.bytes[start - 1] == b'.' && !at.bytes[..start].ends_with(b"..");
        let is_word = !is_part
            && word.len() < 32
            && if self.rules.any_case {
                self.rules
                    .words
                    .contains(word.to_ascii_lowercase().as_str())
            } else {
                self.rules.words.contains(word)
            };
        let is_name_before = matches!(
            word,
            "this" | "self" | "super" | "null" | "true" | "false" | "nil"
        );
        self.is_value = !is_word || is_name_before;
        if is_word {
            at.mark(start, Class::Word);
        } else if is_own {
            at.mark(start, Class::Name);
        }
    }

    /// Whether a pattern is here, and past it if so.
    fn pattern(&self, at: &mut At) -> bool {
        let start = at.at;
        let end = at.line_end(self.end).min(start + PATTERN);
        let (mut n, mut in_class) = (start + 1, false);
        while n < end {
            match at.bytes[n] {
                b'\\' => n += 1,
                b'[' => in_class = true,
                b']' => in_class = false,
                b'/' if !in_class => {
                    // With nothing in it, it is none.
                    if n > start + 1 {
                        at.at = n + 1;
                        at.skip(|b| b.is_ascii_alphabetic(), self.end);
                    }
                    return n > start + 1;
                }
                _ => {}
            }
            n += 1;
        }
        false
    }
}

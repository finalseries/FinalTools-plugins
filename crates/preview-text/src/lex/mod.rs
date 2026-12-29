//! Which parts of a text are words of its language, strings, comments and so on. A guess by the look of it, not by a grammar:
//! it is only for colours. Every byte is looked at a fixed number of times at most, whatever is in the file.

use std::cell::Cell;

mod code;
mod lines;
mod marks;
mod words;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Class {
    /// A word of the language.
    Word,
    /// A string, and what was added in a patch.
    Text,
    /// A comment.
    Note,
    Number,
    /// What something is called: a tag, a key, a heading.
    Name,
    /// Taken out in a patch.
    Gone,
}

/// From one byte up to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub start: u32,
    pub end: u32,
    pub class: Class,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lang {
    C,
    Cs,
    Java,
    Kotlin,
    Swift,
    Go,
    Rust,
    Python,
    Ruby,
    Php,
    Js,
    Ts,
    Css,
    Scss,
    Html,
    Xml,
    Json,
    Yaml,
    Toml,
    Ini,
    Sql,
    Sh,
    PowerShell,
    Bat,
    Lua,
    R,
    Dart,
    Diff,
    Markdown,
}

impl Lang {
    /// `extension` is in small letters.
    pub fn of(extension: &str) -> Option<Lang> {
        Some(match extension {
            "c" | "h" | "cpp" | "hpp" => Lang::C,
            "cs" => Lang::Cs,
            "java" => Lang::Java,
            "kt" => Lang::Kotlin,
            "swift" => Lang::Swift,
            "go" => Lang::Go,
            "rs" => Lang::Rust,
            "py" => Lang::Python,
            "rb" => Lang::Ruby,
            "php" => Lang::Php,
            "js" | "mjs" | "jsx" => Lang::Js,
            "ts" | "tsx" => Lang::Ts,
            "css" => Lang::Css,
            "scss" => Lang::Scss,
            "html" | "htm" => Lang::Html,
            "xml" | "svg" => Lang::Xml,
            "json" => Lang::Json,
            "yaml" | "yml" => Lang::Yaml,
            "toml" => Lang::Toml,
            "ini" | "cfg" | "conf" => Lang::Ini,
            "sql" => Lang::Sql,
            "sh" => Lang::Sh,
            "ps1" => Lang::PowerShell,
            "bat" | "cmd" => Lang::Bat,
            "lua" => Lang::Lua,
            "r" => Lang::R,
            "dart" => Lang::Dart,
            "diff" | "patch" => Lang::Diff,
            "md" => Lang::Markdown,
            _ => return None,
        })
    }
}

impl Lang {
    /// By an extension, or by what people call the language. Only the first word says it: what comes after it is for
    /// others.
    pub fn named(name: &str) -> Option<Lang> {
        let word =
            name.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '{' | '}'));
        let word = word
            .map(|w| w.trim_start_matches('.'))
            .find(|w| !w.is_empty())?;
        let word = word.to_ascii_lowercase();
        Lang::of(&word).or_else(|| {
            Some(match &*word {
                "c++" | "cc" | "cxx" | "hxx" | "objc" => Lang::C,
                "c#" | "csharp" => Lang::Cs,
                "kotlin" | "kts" => Lang::Kotlin,
                "golang" => Lang::Go,
                "rust" => Lang::Rust,
                "python" | "python3" | "py3" => Lang::Python,
                "ruby" => Lang::Ruby,
                "javascript" | "node" | "cjs" => Lang::Js,
                "typescript" | "mts" | "cts" => Lang::Ts,
                "xhtml" => Lang::Html,
                "json5" | "jsonc" => Lang::Json,
                "dosini" | "properties" => Lang::Ini,
                "bash" | "shell" | "zsh" | "shellscript" => Lang::Sh,
                "powershell" | "pwsh" | "psm1" => Lang::PowerShell,
                "batch" | "batchfile" | "dos" => Lang::Bat,
                "markdown" | "mkd" => Lang::Markdown,
                _ => return None,
            })
        })
    }
}

/// In order, and none over another.
pub(crate) fn colour(text: &str, lang: Lang) -> Vec<Span> {
    let mut at = At::new(text);
    match lang {
        Lang::Html | Lang::Xml | Lang::Php => marks::marks(&mut at, lang),
        Lang::Css | Lang::Scss => lines::styles(&mut at, text.len(), lang == Lang::Scss),
        Lang::Yaml => lines::yaml(&mut at),
        Lang::Ini => lines::ini(&mut at),
        Lang::Bat => lines::bat(&mut at),
        Lang::Diff => lines::diff(&mut at),
        Lang::Markdown => lines::markdown(&mut at),
        _ => code::code(&mut at, text.len(), &words::of(lang)),
    }
    at.spans
}

/// Where one is in the text, and what was found up to there.
pub(crate) struct At<'a> {
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
    spans: Vec<Span>,
    /// From where on it was looked for the end of a line last, and where that is: a line may be all of the text.
    line: Cell<(usize, usize)>,
    /// How many times the end of a text was looked for in all the rest, and was not there.
    vain: usize,
}

impl<'a> At<'a> {
    fn new(text: &'a str) -> At<'a> {
        At {
            text,
            bytes: text.as_bytes(),
            at: 0,
            spans: Vec::new(),
            line: Cell::new((1, 0)),
            vain: 0,
        }
    }

    /// The byte that comes, and 0 at the end.
    fn byte(&self) -> u8 {
        self.peek(0)
    }

    fn peek(&self, n: usize) -> u8 {
        self.bytes.get(self.at + n).copied().unwrap_or(0)
    }

    fn is(&self, what: &str) -> bool {
        self.bytes[self.at..].starts_with(what.as_bytes())
    }

    /// The same, however it is written.
    fn is_any_case(&self, what: &str) -> bool {
        let there = self.bytes.get(self.at..self.at + what.len());
        there.is_some_and(|there| there.eq_ignore_ascii_case(what.as_bytes()))
    }

    /// From `start` to here.
    fn mark(&mut self, start: usize, class: Class) {
        self.mark_to(start, self.at, class);
    }

    fn mark_to(&mut self, start: usize, end: usize, class: Class) {
        debug_assert!(self.spans.last().is_none_or(|s| s.end as usize <= start));
        if start >= end {
            return;
        }
        match self.spans.last_mut() {
            Some(last) if last.class == class && last.end as usize == start => {
                last.end = end as u32;
            }
            _ => self.spans.push(Span {
                start: start as u32,
                end: end as u32,
                class,
            }),
        }
    }

    /// Where this line ends, and no further than `end`.
    fn line_end(&self, end: usize) -> usize {
        let (from, to) = self.line.get();
        if !(from..=to).contains(&self.at) {
            let rest = memchr::memchr2(b'\r', b'\n', &self.bytes[self.at..]);
            let to = rest.map_or(self.bytes.len(), |n| self.at + n);
            self.line.set((self.at, to));
        }
        self.line.get().1.min(end)
    }

    /// Where `what` ends when it comes next, and `end` if it does not.
    fn past(&self, what: &str, from: usize, end: usize) -> usize {
        let from = from.min(end);
        let found = memchr::memmem::find(&self.bytes[from..end], what.as_bytes());
        found.map_or(end, |n| from + n + what.len())
    }

    /// To the beginning of the next line.
    fn next_line(&mut self) {
        self.at = self.line_end(self.bytes.len());
        self.at += match (self.byte(), self.peek(1)) {
            (b'\r', b'\n') => 2,
            _ => 1,
        };
        self.at = self.at.min(self.bytes.len());
    }

    fn skip(&mut self, what: impl Fn(u8) -> bool, end: usize) {
        while self.at < end && what(self.bytes[self.at]) {
            self.at += 1;
        }
    }
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t')
}

/// Of a name. Whatever is not ASCII may be a letter.
fn is_letter(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

#[cfg(test)]
mod tests;

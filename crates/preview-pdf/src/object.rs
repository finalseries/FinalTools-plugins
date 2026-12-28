//! What a PDF is made of, as it is written (ISO 32000-1, 7.2 and 7.3), and written again.

use std::io::Write;

/// How deep one may be in another.
const DEEP: usize = 100;

#[derive(Clone, Debug, PartialEq)]
pub enum Object {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    Text(Vec<u8>),
    Name(Vec<u8>),
    Array(Vec<Object>),
    Dict(Dict),
    /// The one with this number and generation.
    Ref(u32, u16),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dict(pub Vec<(Vec<u8>, Object)>);

/// Why something could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    /// It goes on after what there is of it.
    Short,
    Wrong,
}

impl Object {
    pub fn int(&self) -> Option<i64> {
        match self {
            Object::Int(n) => Some(*n),
            Object::Real(n) if n.fract() == 0.0 && n.abs() < 1e15 => Some(*n as i64),
            _ => None,
        }
    }

    pub fn number(&self) -> Option<f64> {
        match self {
            Object::Int(n) => Some(*n as f64),
            Object::Real(n) => Some(*n),
            _ => None,
        }
    }

    pub fn name(&self) -> Option<&[u8]> {
        match self {
            Object::Name(name) => Some(name),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&[u8]> {
        match self {
            Object::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn dict(&self) -> Option<&Dict> {
        match self {
            Object::Dict(dict) => Some(dict),
            _ => None,
        }
    }

    pub fn array(&self) -> Option<&[Object]> {
        match self {
            Object::Array(all) => Some(all),
            _ => None,
        }
    }

    pub fn is(&self, name: &[u8]) -> bool {
        self.name() == Some(name)
    }

    /// Changes all texts in it.
    pub fn texts(&mut self, change: &mut impl FnMut(&mut Vec<u8>)) {
        match self {
            Object::Text(text) => change(text),
            Object::Array(all) => all.iter_mut().for_each(|o| o.texts(change)),
            Object::Dict(dict) => dict.0.iter_mut().for_each(|(_, o)| o.texts(change)),
            _ => {}
        }
    }

    pub fn write(&self, to: &mut Vec<u8>) {
        match self {
            Object::Null => to.extend(b"null"),
            Object::Bool(is) => to.extend(if *is { &b"true"[..] } else { b"false" }),
            Object::Int(n) => put(to, format_args!("{n}")),
            Object::Real(n) => put(to, format_args!("{n}")),
            Object::Text(text) => {
                to.push(b'<');
                text.iter().for_each(|b| put(to, format_args!("{b:02x}")));
                to.push(b'>');
            }
            Object::Name(name) => write_name(name, to),
            Object::Array(all) => {
                to.push(b'[');
                for one in all {
                    one.write(to);
                    to.push(b' ');
                }
                to.push(b']');
            }
            Object::Dict(dict) => {
                to.extend(b"<<");
                for (name, value) in &dict.0 {
                    write_name(name, to);
                    to.push(b' ');
                    value.write(to);
                }
                to.extend(b">>");
            }
            Object::Ref(number, generation) => put(to, format_args!("{number} {generation} R")),
        }
    }
}

fn put(to: &mut Vec<u8>, what: std::fmt::Arguments) {
    // There is always room for more.
    let _ = to.write_fmt(what);
}

fn write_name(name: &[u8], to: &mut Vec<u8>) {
    to.push(b'/');
    for &b in name {
        if is_regular(b) && b.is_ascii_graphic() && b != b'#' {
            to.push(b);
        } else {
            put(to, format_args!("#{b:02x}"));
        }
    }
}

impl Dict {
    pub fn get(&self, name: &[u8]) -> &Object {
        let found = self.0.iter().find(|(n, _)| n == name);
        found.map_or(&Object::Null, |(_, value)| value)
    }

    pub fn has(&self, name: &[u8]) -> bool {
        *self.get(name) != Object::Null
    }

    pub fn set(&mut self, name: &[u8], value: Object) {
        self.0.retain(|(n, _)| n != name);
        self.0.push((name.to_vec(), value));
    }
}

pub fn is_space(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}

fn is_delimiter(b: u8) -> bool {
    b"()<>[]{}/%".contains(&b)
}

pub fn is_regular(b: u8) -> bool {
    !is_space(b) && !is_delimiter(b)
}

/// Reads one after another.
pub struct Reader<'a> {
    pub bytes: &'a [u8],
    pub at: usize,
    /// Nothing comes after it. If not, what touches its end may go on.
    is_all: bool,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8], at: usize, is_all: bool) -> Reader<'a> {
        Reader { bytes, at, is_all }
    }

    fn end(&self) -> Bad {
        if self.is_all {
            Bad::Wrong
        } else {
            Bad::Short
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    pub fn skip(&mut self) {
        while let Some(b) = self.peek() {
            if b == b'%' {
                let rest = &self.bytes[self.at..];
                let line = memchr::memchr2(b'\r', b'\n', rest);
                self.at += line.unwrap_or(rest.len());
            } else if is_space(b) {
                self.at += 1;
            } else {
                break;
            }
        }
    }

    /// What is written without a break, such as a number.
    pub fn word(&mut self) -> Result<&'a [u8], Bad> {
        self.skip();
        let rest = self.bytes.get(self.at..).unwrap_or_default();
        let length = rest.iter().position(|b| !is_regular(*b));
        let word = match length {
            None if !self.is_all || rest.is_empty() => return Err(self.end()),
            length => &rest[..length.unwrap_or(rest.len())],
        };
        self.at += word.len();
        Ok(word)
    }

    /// Whether this word comes next, which is then taken.
    pub fn takes(&mut self, word: &[u8]) -> Result<bool, Bad> {
        let before = self.at;
        if self.word()? == word {
            return Ok(true);
        }
        self.at = before;
        Ok(false)
    }

    pub fn unsigned(&mut self) -> Result<u64, Bad> {
        number(self.word()?).ok_or(Bad::Wrong)
    }

    pub fn object(&mut self) -> Result<Object, Bad> {
        self.inside(0)
    }

    fn inside(&mut self, depth: usize) -> Result<Object, Bad> {
        if depth > DEEP {
            return Err(Bad::Wrong);
        }
        self.skip();
        let next = self.bytes.get(self.at + 1).copied();
        match self.peek().ok_or(self.end())? {
            b'/' => self.name().map(Object::Name),
            b'(' => self.text().map(Object::Text),
            b'<' if next.is_none() => Err(self.end()),
            b'<' if next == Some(b'<') => {
                self.at += 2;
                self.dict(depth).map(Object::Dict)
            }
            b'<' => self.hex().map(Object::Text),
            b'[' => {
                self.at += 1;
                let mut all = Vec::new();
                loop {
                    self.skip();
                    if self.peek().ok_or(self.end())? == b']' {
                        self.at += 1;
                        return Ok(Object::Array(all));
                    }
                    all.push(self.inside(depth + 1)?);
                }
            }
            b if is_delimiter(b) => Err(Bad::Wrong),
            _ => self.plain(),
        }
    }

    fn dict(&mut self, depth: usize) -> Result<Dict, Bad> {
        let mut dict = Dict::default();
        loop {
            self.skip();
            match self.peek().ok_or(self.end())? {
                b'>' => match self.bytes.get(self.at + 1) {
                    None => return Err(self.end()),
                    Some(b'>') => {
                        self.at += 2;
                        return Ok(dict);
                    }
                    Some(_) => return Err(Bad::Wrong),
                },
                b'/' => {
                    let name = self.name()?;
                    self.skip();
                    // A name with nothing to it.
                    if self.bytes[self.at..].starts_with(b">>") {
                        continue;
                    }
                    let value = self.inside(depth + 1)?;
                    if value != Object::Null {
                        dict.0.push((name, value));
                    }
                }
                _ => return Err(Bad::Wrong),
            }
        }
    }

    fn name(&mut self) -> Result<Vec<u8>, Bad> {
        self.at += 1;
        let rest = &self.bytes[self.at..];
        let length = rest.iter().position(|b| !is_regular(*b));
        if length.is_none() && !self.is_all {
            return Err(Bad::Short);
        }
        let raw = &rest[..length.unwrap_or(rest.len())];
        self.at += raw.len();
        let mut name = Vec::with_capacity(raw.len());
        let mut at = 0;
        while at < raw.len() {
            let hex = raw
                .get(at + 1..at + 3)
                .and_then(|h| Some((digit(h[0])?, digit(h[1])?)));
            match (raw[at], hex) {
                (b'#', Some((high, low))) => {
                    name.push(high << 4 | low);
                    at += 3;
                }
                (b, _) => {
                    name.push(b);
                    at += 1;
                }
            }
        }
        Ok(name)
    }

    fn hex(&mut self) -> Result<Vec<u8>, Bad> {
        self.at += 1;
        let (mut text, mut half) = (Vec::new(), None);
        loop {
            let b = self.peek().ok_or(self.end())?;
            self.at += 1;
            match (digit(b), half) {
                (Some(low), Some(high)) => {
                    text.push(high << 4 | low);
                    half = None;
                }
                (Some(high), None) => half = Some(high),
                (None, _) if b == b'>' => break,
                (None, _) if is_space(b) => {}
                _ => return Err(Bad::Wrong),
            }
        }
        text.extend(half.map(|high| high << 4));
        Ok(text)
    }

    fn text(&mut self) -> Result<Vec<u8>, Bad> {
        self.at += 1;
        let (mut text, mut depth) = (Vec::new(), 0);
        let next = |this: &mut Self| {
            let b = this.peek().ok_or(this.end());
            this.at += 1;
            b
        };
        loop {
            match next(self)? {
                b'(' => {
                    depth += 1;
                    text.push(b'(');
                }
                b')' if depth == 0 => return Ok(text),
                b')' => {
                    depth -= 1;
                    text.push(b')');
                }
                b'\r' => {
                    if self.peek().ok_or(self.end())? == b'\n' {
                        self.at += 1;
                    }
                    text.push(b'\n');
                }
                b'\\' => match next(self)? {
                    b'n' => text.push(b'\n'),
                    b'r' => text.push(b'\r'),
                    b't' => text.push(b'\t'),
                    b'b' => text.push(8),
                    b'f' => text.push(12),
                    b'\n' => {}
                    b'\r' => {
                        if self.peek().ok_or(self.end())? == b'\n' {
                            self.at += 1;
                        }
                    }
                    b @ b'0'..=b'7' => {
                        let mut code = u32::from(b - b'0');
                        for _ in 0..2 {
                            match self.peek().ok_or(self.end())? {
                                b @ b'0'..=b'7' => code = code * 8 + u32::from(b - b'0'),
                                _ => break,
                            }
                            self.at += 1;
                        }
                        text.push(code as u8);
                    }
                    b => text.push(b),
                },
                b => text.push(b),
            }
        }
    }

    /// A number, a reference, or one of the three words.
    fn plain(&mut self) -> Result<Object, Bad> {
        let word = self.word()?;
        match word {
            b"null" => return Ok(Object::Null),
            b"true" => return Ok(Object::Bool(true)),
            b"false" => return Ok(Object::Bool(false)),
            _ => {}
        }
        if let Some(first) = number(word).and_then(|n| u32::try_from(n).ok()) {
            let after = self.at;
            let mut rest = || -> Result<Option<u16>, Bad> {
                self.skip();
                // Not even a digit: nothing to wait for.
                if self.peek().is_some_and(|b| !b.is_ascii_digit()) {
                    return Ok(None);
                }
                let generation = number(self.word()?).and_then(|n| u16::try_from(n).ok());
                Ok(if generation.is_some() && self.takes(b"R")? {
                    generation
                } else {
                    None
                })
            };
            match rest() {
                Ok(Some(generation)) => return Ok(Object::Ref(first, generation)),
                Err(Bad::Short) => return Err(Bad::Short),
                _ => self.at = after,
            }
        }
        let text = std::str::from_utf8(word).map_err(|_| Bad::Wrong)?;
        if let Ok(n) = text.parse() {
            return Ok(Object::Int(n));
        }
        let is_real = text.bytes().all(|b| b"+-.0123456789".contains(&b));
        let real = text.parse::<f64>().ok().filter(|_| is_real);
        real.map(Object::Real).ok_or(Bad::Wrong)
    }
}

fn number(word: &[u8]) -> Option<u64> {
    let is_one = !word.is_empty() && word.iter().all(u8::is_ascii_digit);
    std::str::from_utf8(word)
        .ok()
        .filter(|_| is_one)?
        .parse()
        .ok()
}

fn digit(b: u8) -> Option<u8> {
    (b as char).to_digit(16).map(|d| d as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &[u8]) -> Result<Object, Bad> {
        Reader::new(text, 0, true).object()
    }

    #[test]
    fn everything_that_can_be_written_is_read_as_it_was() {
        let all =
            b"<</A[1 -2 +3 .5 -4.5 1.25 5 0 R 7 8]/B(a\\(b(c)\\)\\n\\101\\7z\\\r\nq\r\n)/C<4 1 4>\
            /D true/E null/F#20G/H#2/I<<>>%what\n/J 3 >>";
        let object = read(all).unwrap();
        let dict = object.dict().unwrap();
        let array = dict.get(b"A").array().unwrap();
        assert_eq!(array.len(), 9);
        assert_eq!(array[6], Object::Ref(5, 0));
        assert_eq!((array[3].number(), array[4].int()), (Some(0.5), None));
        assert_eq!(dict.get(b"B").text(), Some(&b"a(b(c))\nA\x07zq\n"[..]));
        assert_eq!(dict.get(b"C").text(), Some(&b"A@"[..]));
        assert!(!dict.has(b"E") && dict.get(b"F G").is(b"H#2"));
        assert_eq!(dict.get(b"J").int(), Some(3));
        let mut again = Vec::new();
        object.write(&mut again);
        assert_eq!(read(&again), Ok(object));
    }

    #[test]
    fn what_ends_too_early_is_told_from_what_is_wrong() {
        let all = b"<</A[1 2 0 R(x\\1)<41>]/B 12>> ";
        assert!(Reader::new(all, 0, false).object().is_ok());
        for end in 0..all.len() - 1 {
            let short = Reader::new(&all[..end], 0, false).object();
            assert_eq!(short, Err(Bad::Short), "{end}");
            assert_eq!(read(&all[..end]), Err(Bad::Wrong), "{end}");
        }
        for wrong in [
            "<<1 2>>",
            "]",
            "<4x>",
            "1e5",
            "obj",
            "<</A>",
            "99999999999999999999x",
        ] {
            assert_eq!(read(wrong.as_bytes()), Err(Bad::Wrong), "{wrong}");
        }
        assert_eq!(read(&b"[".repeat(1_000_000)), Err(Bad::Wrong));
        assert_eq!(read(b"5"), Ok(Object::Int(5)));
        assert_eq!(read(b"5 6"), Ok(Object::Int(5)));
    }
}

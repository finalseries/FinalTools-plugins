//! What a page is drawn with: operators and what is given to them, each with its place in the bytes, so that one can be
//! changed and all others stay as they were.

use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f64),
    Name(Vec<u8>),
    Text(Vec<u8>),
    List(Vec<Value>),
    /// A dictionary, or a word such as `true`. What is in it is not needed here.
    Other,
}

impl Value {
    pub fn number(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub struct Op {
    /// From the first thing given to it to the end of its name.
    pub span: Range<usize>,
    pub name: Vec<u8>,
    pub given: Vec<Value>,
}

impl Op {
    /// The numbers given to it, when there are as many as it takes.
    pub fn numbers<const N: usize>(&self) -> Option<[f64; N]> {
        let all: Vec<f64> = self.given.iter().filter_map(Value::number).collect();
        all.try_into().ok()
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

fn blank(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}

fn mark(b: u8) -> bool {
    matches!(
        b,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

fn hex(b: u8) -> Option<u8> {
    (b as char).to_digit(16).map(|d| d as u8)
}

impl Reader<'_> {
    fn peek(&self, on: usize) -> u8 {
        self.bytes.get(self.at + on).copied().unwrap_or(0)
    }

    fn done(&self) -> bool {
        self.at >= self.bytes.len()
    }

    fn skip(&mut self) {
        while !self.done() {
            match self.peek(0) {
                b'%' => {
                    while !self.done() && !matches!(self.peek(0), b'\r' | b'\n') {
                        self.at += 1;
                    }
                }
                b if blank(b) => self.at += 1,
                _ => break,
            }
        }
    }

    fn word(&mut self) -> &[u8] {
        let from = self.at;
        while !self.done() && !blank(self.peek(0)) && !mark(self.peek(0)) {
            self.at += 1;
        }
        &self.bytes[from..self.at]
    }

    fn name(&mut self) -> Vec<u8> {
        self.at += 1;
        let raw = self.word();
        let mut out = Vec::with_capacity(raw.len());
        let mut i = 0;
        while i < raw.len() {
            let code = (raw[i] == b'#').then(|| {
                let (a, b) = (raw.get(i + 1)?, raw.get(i + 2)?);
                Some(hex(*a)? << 4 | hex(*b)?)
            });
            if let Some(byte) = code.flatten() {
                out.push(byte);
                i += 3;
            } else {
                out.push(raw[i]);
                i += 1;
            }
        }
        out
    }

    fn text(&mut self) -> Vec<u8> {
        self.at += 1;
        let (mut out, mut deep) = (Vec::new(), 0);
        while !self.done() {
            let b = self.peek(0);
            self.at += 1;
            match b {
                b'(' => {
                    deep += 1;
                    out.push(b);
                }
                b')' if deep == 0 => break,
                b')' => {
                    deep -= 1;
                    out.push(b);
                }
                b'\\' => {
                    let b = self.peek(0);
                    self.at += 1;
                    match b {
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'\r' => self.at += usize::from(self.peek(0) == b'\n'),
                        b'\n' => {}
                        b'0'..=b'7' => {
                            let mut code = u32::from(b - b'0');
                            for _ in 0..2 {
                                if !matches!(self.peek(0), b'0'..=b'7') || self.done() {
                                    break;
                                }
                                code = code * 8 + u32::from(self.peek(0) - b'0');
                                self.at += 1;
                            }
                            out.push(code as u8);
                        }
                        other => out.push(other),
                    }
                }
                // However its line ends, it is one byte.
                b'\r' => {
                    self.at += usize::from(self.peek(0) == b'\n');
                    out.push(b'\n');
                }
                other => out.push(other),
            }
        }
        out
    }

    fn hexes(&mut self) -> Vec<u8> {
        self.at += 1;
        let mut digits = Vec::new();
        while !self.done() {
            let b = self.peek(0);
            self.at += 1;
            if b == b'>' {
                break;
            }
            digits.extend(hex(b));
        }
        if digits.len() % 2 == 1 {
            digits.push(0);
        }
        digits.chunks(2).map(|d| d[0] << 4 | d[1]).collect()
    }

    /// The next thing that is no operator; none before one, which is left.
    fn value(&mut self, deep: u32) -> Option<Value> {
        self.skip();
        if self.done() {
            return None;
        }
        Some(match self.peek(0) {
            b'/' => Value::Name(self.name()),
            b'(' => Value::Text(self.text()),
            b'<' if self.peek(1) == b'<' => {
                self.at += 2;
                loop {
                    self.skip();
                    if self.done() {
                        break;
                    }
                    if self.peek(0) == b'>' {
                        self.at += 2;
                        break;
                    }
                    if deep > 60 || self.value(deep + 1).is_none() && self.word().is_empty() {
                        self.at += 1;
                    }
                }
                self.at = self.at.min(self.bytes.len());
                Value::Other
            }
            b'<' => Value::Text(self.hexes()),
            b'[' => {
                self.at += 1;
                let mut list = Vec::new();
                loop {
                    self.skip();
                    if self.done() {
                        break;
                    }
                    if self.peek(0) == b']' {
                        self.at += 1;
                        break;
                    }
                    if deep > 60 {
                        self.at += 1;
                    } else if let Some(value) = self.value(deep + 1) {
                        list.push(value);
                    } else if self.word().is_empty() {
                        self.at += 1;
                    }
                }
                Value::List(list)
            }
            b'0'..=b'9' | b'+' | b'-' | b'.' => {
                let word = self.word();
                Value::Number(number(word))
            }
            _ => {
                let from = self.at;
                if matches!(self.word(), b"true" | b"false" | b"null") {
                    return Some(Value::Other);
                }
                self.at = from;
                return None;
            }
        })
    }

    /// The bytes of a picture that is in the midst of the operators.
    fn picture(&mut self) {
        self.at += 1;
        while !self.done() {
            let ends = self.peek(0) == b'E'
                && self.peek(1) == b'I'
                && blank(self.bytes[self.at - 1])
                && (self.at + 2 >= self.bytes.len() || blank(self.peek(2)));
            if ends {
                // Not two of its bytes that say the same: text follows.
                let rest = &self.bytes[(self.at + 2).min(self.bytes.len())..];
                if rest
                    .iter()
                    .take(12)
                    .all(|b| blank(*b) || (32..127).contains(b))
                {
                    self.at += 2;
                    return;
                }
            }
            self.at += 1;
        }
    }
}

fn number(word: &[u8]) -> f64 {
    let word = std::str::from_utf8(word).unwrap_or("0");
    word.parse().unwrap_or_else(|_| {
        // `--5` and `1-2` are in files, too.
        let sign = if word.starts_with('-') { -1. } else { 1. };
        let word = word.trim_start_matches(['-', '+']);
        let end = word
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(word.len());
        sign * word[..end].parse().unwrap_or(0.)
    })
}

pub fn read(bytes: &[u8]) -> Vec<Op> {
    let mut reader = Reader { bytes, at: 0 };
    let mut out = Vec::new();
    let mut given = Vec::new();
    let mut from = None;
    loop {
        reader.skip();
        if reader.done() {
            return out;
        }
        let start = *from.get_or_insert(reader.at);
        if let Some(value) = reader.value(0) {
            given.push(value);
            continue;
        }
        let name = reader.word().to_vec();
        if name.is_empty() {
            // A bracket without its other one.
            reader.at += 1;
            continue;
        }
        if name == b"ID" {
            reader.picture();
        }
        out.push(Op {
            span: start..reader.at,
            name,
            given: std::mem::take(&mut given),
        });
        from = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operators_and_their_places() {
        let bytes = b"q 1 0 0 -1.5 .5 +2 cm % note\nBT /F#31 12 Tf [(a\\(b\\)\\101) -20 <4 1>]TJ (x(y)z)' ET\n\
            /Span <</A [(>>)] /B true>> BDC BI /W 1 ID \x00EI\xff EI Q EMC --3 w";
        let all = read(bytes);
        let names: Vec<_> = all
            .iter()
            .map(|o| String::from_utf8_lossy(&o.name))
            .collect();
        assert_eq!(
            names,
            ["q", "cm", "BT", "Tf", "TJ", "'", "ET", "BDC", "BI", "ID", "Q", "EMC", "w"]
        );
        assert_eq!(all[1].numbers(), Some([1., 0., 0., -1.5, 0.5, 2.]));
        assert_eq!(all[3].given[0], Value::Name(b"F1".to_vec()));
        let list = vec![
            Value::Text(b"a(b)A".to_vec()),
            Value::Number(-20.),
            Value::Text(b"A".to_vec()),
        ];
        assert_eq!(all[4].given, [Value::List(list)]);
        assert_eq!(&bytes[all[5].span.clone()], b"(x(y)z)'");
        assert_eq!(all[12].numbers(), Some([-3.]));
        for cut in 0..bytes.len() {
            read(&bytes[..cut]);
        }
    }
}

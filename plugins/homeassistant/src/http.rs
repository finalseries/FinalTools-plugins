//! As much of HTTP as the sign-in needs: one question on a connection of its own.

use std::io::{BufRead, BufReader, Read};

use crate::address::Address;
use crate::net::{self, Trouble};

const MAX_HEAD: u64 = 32 << 10;
const MAX_BODY: u64 = 1 << 20;
pub const AGENT: &str = concat!("FinalTools-homeassistant/", env!("CARGO_PKG_VERSION"));

/// Posts `form`, or gets when there is none. The status and the body.
pub fn ask(
    to: &Address,
    path: &str,
    form: Option<&[(&str, &str)]>,
) -> Result<(u16, Vec<u8>), Trouble> {
    let (reader, writer) = net::connect(to)?;
    let place = to.place();
    let common = format!(
        "Host: {place}\r\nUser-Agent: {AGENT}\r\nAccept: application/json\r\nConnection: close\r\n"
    );
    let question = match form {
        None => format!("GET {path} HTTP/1.1\r\n{common}\r\n"),
        Some(form) => {
            let form = query(form);
            let kind = "Content-Type: application/x-www-form-urlencoded";
            let length = form.len();
            format!(
                "POST {path} HTTP/1.1\r\n{common}{kind}\r\nContent-Length: {length}\r\n\r\n{form}"
            )
        }
    };
    writer.send(question.as_bytes())?;
    answer(&mut BufReader::new(reader))
}

fn answer(from: &mut impl BufRead) -> Result<(u16, Vec<u8>), Trouble> {
    let head = head(from)?;
    let mut parts = head[0].split(' ');
    let status = parts
        .next()
        .filter(|p| p.starts_with("HTTP/1."))
        .and_then(|_| parts.next()?.parse().ok());
    let status = status.ok_or(Trouble::Other)?;
    let is_chunked = value(&head, "transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().ends_with("chunked"));
    let mut body = Vec::new();
    if is_chunked {
        chunks(from, &mut body)?;
        return Ok((status, body));
    }
    let length = match value(&head, "content-length") {
        Some(length) => Some(length.parse::<u64>().map_err(|_| Trouble::Other)?),
        None => None,
    };
    if length.is_some_and(|l| l > MAX_BODY) {
        return Err(Trouble::Other);
    }
    // Without a length one byte more tells that it is too long.
    from.take(length.unwrap_or(MAX_BODY + 1))
        .read_to_end(&mut body)?;
    match length {
        Some(length) if length != body.len() as u64 => Err(Trouble::Lost),
        None if body.len() as u64 > MAX_BODY => Err(Trouble::Other),
        _ => Ok((status, body)),
    }
}

fn chunks(from: &mut impl BufRead, body: &mut Vec<u8>) -> Result<(), Trouble> {
    loop {
        let size = line(from)?;
        let size = size.split(';').next().unwrap_or_default().trim();
        let size = u64::from_str_radix(size, 16).map_err(|_| Trouble::Other)?;
        if size == 0 {
            // What may follow says nothing that is wanted here.
            return Ok(());
        }
        if size > MAX_BODY - body.len() as u64 {
            return Err(Trouble::Other);
        }
        let old = body.len();
        body.resize(old + size as usize, 0);
        from.read_exact(&mut body[old..])?;
        if !line(from)?.is_empty() {
            return Err(Trouble::Other);
        }
    }
}

fn line(from: &mut impl BufRead) -> Result<String, Trouble> {
    let mut line = String::new();
    from.take(MAX_HEAD).read_line(&mut line)?;
    let whole = line.strip_suffix('\n').ok_or(Trouble::Lost)?;
    Ok(whole.strip_suffix('\r').unwrap_or(whole).into())
}

/// The lines before the body, of which there is at least one.
pub fn head(from: &mut impl BufRead) -> Result<Vec<String>, Trouble> {
    let (mut head, mut room) = (Vec::new(), MAX_HEAD as usize);
    loop {
        let line = line(from)?;
        room = room.checked_sub(line.len() + 1).ok_or(Trouble::Other)?;
        match line.is_empty() {
            true if head.is_empty() => return Err(Trouble::Other),
            true => return Ok(head),
            false => head.push(line),
        }
    }
}

/// A header's, by its name in lower case.
pub fn value<'a>(head: &'a [String], name: &str) -> Option<&'a str> {
    let all = head.iter().skip(1).filter_map(|l| l.split_once(':'));
    let mut own = all.filter(|(n, _)| n.eq_ignore_ascii_case(name));
    own.next().map(|(_, v)| v.trim())
}

/// `a=b&c=d`, with what is not plain written as `%20`.
pub fn query(pairs: &[(&str, &str)]) -> String {
    let pairs = pairs
        .iter()
        .map(|(name, value)| format!("{}={}", escaped(name), escaped(value)));
    pairs.collect::<Vec<_>>().join("&")
}

fn escaped(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b.into());
            }
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The other way round, for one name.
pub fn asked(query: &str, name: &str) -> Option<String> {
    let mut pairs = query.split('&').filter_map(|p| p.split_once('='));
    let (_, value) = pairs.find(|(n, _)| *n == name)?;
    let (mut out, mut rest) = (Vec::new(), value.bytes());
    while let Some(b) = rest.next() {
        out.push(match b {
            b'%' => {
                let digit = |b: Option<u8>| char::from(b?).to_digit(16);
                (digit(rest.next())? * 16 + digit(rest.next())?) as u8
            }
            b'+' => b' ',
            b => b,
        });
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<(u16, Vec<u8>), Trouble> {
        answer(&mut text.as_bytes())
    }

    #[test]
    fn an_answer_is_read_however_its_length_is_told() {
        for text in [
            "HTTP/1.1 200 OK\r\ncontent-length: 5\r\n\r\nhello and more",
            "HTTP/1.1 200 OK\r\n\r\nhello",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: Chunked\r\n\r\n2\r\nhe\r\n3;x=y\r\nllo\r\n0\r\n\r\n",
        ] {
            assert_eq!(read(text), Ok((200, b"hello".to_vec())), "{text}");
        }
    }

    #[test]
    fn what_is_cut_off_or_no_http_is_no_answer() {
        let cut = "HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nhello";
        assert_eq!(read(cut), Err(Trouble::Lost));
        assert_eq!(read("HTTP/1.1 200"), Err(Trouble::Lost));
        assert_eq!(read("SSH-2.0-x\r\n\r\n"), Err(Trouble::Other));
        let long = "HTTP/1.1 200 OK\r\nContent-Length: 99999999\r\n\r\n";
        assert_eq!(read(long), Err(Trouble::Other));
        let endless =
            |more| "HTTP/1.1 200 OK\r\n\r\n".to_owned() + &"x".repeat(MAX_BODY as usize + more);
        assert!(read(&endless(0)).is_ok());
        assert_eq!(read(&endless(1)), Err(Trouble::Other));
        let odd = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\n";
        assert!(read(odd).is_err());
    }

    #[test]
    fn a_query_says_anything() {
        let all = query(&[("a", "http://x/?y=1&z"), ("b", "家 +")]);
        assert_eq!(all, "a=http%3A%2F%2Fx%2F%3Fy%3D1%26z&b=%E5%AE%B6%20%2B");
        assert_eq!(asked(&all, "a").unwrap(), "http://x/?y=1&z");
        assert_eq!(asked(&all, "b").unwrap(), "家 +");
        assert_eq!((asked(&all, "c"), asked("a=%4", "a")), (None, None));
    }
}

//! The WebSocket (RFC 6455) Home Assistant tells everything through, over a connection of [`crate::net`].

use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Result};
use std::time::Duration;

use ring::digest::{digest, SHA1_FOR_LEGACY_USE_ONLY};

use crate::address::Address;
use crate::http::{self, AGENT};
use crate::net::{self, Reader, Trouble, Writer, WAIT};
use crate::random;

const PATH: &str = "/api/websocket";
/// All the states of a large house at once are a few million bytes.
const MAX_MESSAGE: usize = 64 << 20;

const CONTINUED: u8 = 0;
const TEXT: u8 = 1;
const BINARY: u8 = 2;
const CLOSE: u8 = 8;
const PING: u8 = 9;
const PONG: u8 = 10;

/// The side that sends, for any thread.
#[derive(Clone)]
pub struct Sender(Writer);

/// The side that waits for what Home Assistant says.
pub struct Receiver {
    stream: BufReader<Reader>,
    sender: Sender,
}

fn broken(why: &'static str) -> Error {
    Error::new(ErrorKind::InvalidData, why)
}

pub fn connect(to: &Address) -> std::result::Result<(Sender, Receiver), Trouble> {
    let (reader, writer) = net::connect(to)?;
    let key = base64(&random::<16>());
    let place = to.place();
    let question = format!(
        "GET {PATH} HTTP/1.1\r\nHost: {place}\r\nUser-Agent: {AGENT}\r\nUpgrade: websocket\r\n\
         Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    writer.send(question.as_bytes())?;
    let mut stream = BufReader::new(reader);
    let head = http::head(&mut stream)?;
    let is = |name, wanted: &str| {
        http::value(&head, name).is_some_and(|v| v.eq_ignore_ascii_case(wanted))
    };
    let agreed = http::value(&head, "sec-websocket-accept") == Some(&accept(&key));
    if head[0].split(' ').nth(1) != Some("101") || !is("upgrade", "websocket") || !agreed {
        return Err(Trouble::Other);
    }
    let sender = Sender(writer);
    let receiver = Receiver {
        stream,
        sender: sender.clone(),
    };
    Ok((sender, receiver))
}

impl Sender {
    pub fn send(&self, message: &str) -> Result<()> {
        self.frame(TEXT, message.as_bytes())
    }

    fn frame(&self, kind: u8, data: &[u8]) -> Result<()> {
        self.0.send(&frame(kind, data, Some(random())))
    }

    /// Ends the connection, and with it the wait of the [`Receiver`].
    pub fn close(&self) {
        // 1000: all is well.
        let _ = self.frame(CLOSE, &1000u16.to_be_bytes());
        self.0.end();
    }
}

impl Receiver {
    /// Waits this long for the beginning of a message, of which nothing is lost when it comes later.
    pub fn waits(&mut self, wait: Duration) -> Result<bool> {
        self.stream.get_ref().patience(wait)?;
        let came = match self.stream.fill_buf() {
            Ok([]) => Err(ErrorKind::UnexpectedEof.into()),
            Ok(_) => Ok(true),
            Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => Ok(false),
            Err(e) => Err(e),
        };
        self.stream.get_ref().patience(WAIT)?;
        came
    }

    /// The next message, which is on its way.
    pub fn awaited(&mut self) -> Result<Vec<u8>> {
        loop {
            if let Some(message) = self.message()? {
                return Ok(message);
            }
        }
    }

    /// The next message; none when what came was only a sign of life, after which there may be nothing for a long time.
    /// An error is the end of the connection.
    pub fn message(&mut self) -> Result<Option<Vec<u8>>> {
        let mut message: Option<Vec<u8>> = None;
        loop {
            let so_far = message.as_ref().map_or(0, Vec::len);
            let (last, kind, data) = read(&mut self.stream, MAX_MESSAGE - so_far)?;
            match (kind, &mut message) {
                (PING, _) => self.sender.frame(PONG, &data)?,
                (PONG, _) => {}
                (CLOSE, _) => return Err(ErrorKind::ConnectionAborted.into()),
                (TEXT | BINARY, None) if last => return Ok(Some(data)),
                (TEXT | BINARY, None) => message = Some(data),
                (CONTINUED, Some(begun)) => {
                    begun.extend(data);
                    if last {
                        return Ok(message);
                    }
                }
                _ => return Err(broken("a frame out of turn")),
            }
            if message.is_none() {
                return Ok(None);
            }
        }
    }
}

pub fn frame(kind: u8, data: &[u8], mask: Option<[u8; 4]>) -> Vec<u8> {
    let mut frame = vec![0x80 | kind];
    let masked = if mask.is_some() { 0x80 } else { 0 };
    match data.len() {
        length @ ..126 => frame.push(masked | length as u8),
        length @ ..0x1_0000 => {
            frame.push(masked | 126);
            frame.extend((length as u16).to_be_bytes());
        }
        length => {
            frame.push(masked | 127);
            frame.extend((length as u64).to_be_bytes());
        }
    }
    match mask {
        Some(mask) => {
            frame.extend(mask);
            frame.extend(data.iter().zip(mask.iter().cycle()).map(|(d, m)| d ^ m));
        }
        None => frame.extend(data),
    }
    frame
}

/// One frame from the server: whether it is its message's last, its kind and its data, `most` bytes of it.
fn read(stream: &mut impl Read, most: usize) -> Result<(bool, u8, Vec<u8>)> {
    let mut two = [0; 2];
    stream.read_exact(&mut two)?;
    let (last, kind) = (two[0] & 0x80 != 0, two[0] & 0x0f);
    if two[0] & 0x70 != 0 || two[1] & 0x80 != 0 {
        return Err(broken("a frame nobody agreed to"));
    }
    let length = match two[1] {
        126 => {
            let mut length = [0; 2];
            stream.read_exact(&mut length)?;
            u16::from_be_bytes(length).into()
        }
        127 => {
            let mut length = [0; 8];
            stream.read_exact(&mut length)?;
            u64::from_be_bytes(length)
        }
        length => length.into(),
    };
    if kind >= CLOSE && (!last || length > 125) {
        return Err(broken("too much for its kind"));
    }
    let length = usize::try_from(length).ok().filter(|l| *l <= most);
    let mut data = vec![0; length.ok_or(broken("too long"))?];
    stream.read_exact(&mut data)?;
    Ok((last, kind, data))
}

/// What the server answers to `key` when it speaks WebSocket.
pub fn accept(key: &str) -> String {
    let all = format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    base64(digest(&SHA1_FOR_LEGACY_USE_ONLY, all.as_bytes()).as_ref())
}

fn base64(data: &[u8]) -> String {
    let mut out = url_base64(data).replace('-', "+").replace('_', "/");
    while !out.len().is_multiple_of(4) {
        out.push('=');
    }
    out
}

/// As it is in addresses, with nothing at its end.
pub fn url_base64(data: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for three in data.chunks(3) {
        let byte = |i: usize| usize::from(three.get(i).copied().unwrap_or(0));
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for digit in 0..=three.len() {
            out.push(DIGITS[bits >> (18 - 6 * digit) & 63].into());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_to_a_key_is_the_standards() {
        let key = "dGhlIHNhbXBsZSBub25jZQ==";
        assert_eq!(accept(key), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
        assert_eq!(base64(b"the sample nonce"), key);
        assert_eq!(
            (base64(b"a"), url_base64(b"\xff\xff")),
            ("YQ==".into(), "__8".into())
        );
    }

    #[test]
    fn frames_of_every_length_are_read_and_others_refused() {
        for length in [0, 1, 125, 126, 0xffff, 0x1_0000] {
            let data = vec![7; length];
            let sent = frame(TEXT, &data, None);
            assert_eq!(read(&mut &*sent, length).unwrap(), (true, TEXT, data));
            assert!(length == 0 || read(&mut &*sent, length - 1).is_err());
        }
        let masked = frame(TEXT, b"x", Some([1; 4]));
        assert!(read(&mut &*masked, 9).is_err());
        assert!(read(&mut &[0x09u8, 0][..], 9).is_err(), "a ping in pieces");
        assert!(read(&mut &[0xc1u8, 0][..], 9).is_err(), "packed");
    }
}

//! The connection to a Roon Server: as much of a WebSocket client (RFC 6455) as one plain connection inside the local
//! network needs. Windows has a client too, but its connection cannot be ended while a thread waits on it without
//! waiting for the server's leave, which a Roon Server does not give.

use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Result, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

const PATH: &str = "/api";
/// For the connection, for each part of the server's answer to it, and for anything sent.
const WAIT: Duration = Duration::from_secs(2);
/// A cover is some ten kilobytes and a house full of zones not much more.
const MAX_MESSAGE: usize = 16 << 20;
const MAX_HEAD: u64 = 16 << 10;

const CONTINUED: u8 = 0;
const TEXT: u8 = 1;
const BINARY: u8 = 2;
const CLOSE: u8 = 8;
const PING: u8 = 9;
const PONG: u8 = 10;

/// The side that sends, for any thread.
#[derive(Clone)]
pub struct Sender {
    stream: Arc<Mutex<TcpStream>>,
}

/// The side that waits for what the server says.
pub struct Receiver {
    stream: BufReader<TcpStream>,
    sender: Sender,
}

fn broken(why: &'static str) -> Error {
    Error::new(ErrorKind::InvalidData, why)
}

pub fn connect(to: SocketAddr) -> Result<(Sender, Receiver)> {
    let mut stream = TcpStream::connect_timeout(&to, WAIT)?;
    stream.set_nodelay(true)?;
    stream.set_write_timeout(Some(WAIT))?;
    stream.set_read_timeout(Some(WAIT))?;
    let key = base64(&crate::random().to_be_bytes());
    let request = format!(
        "GET {PATH} HTTP/1.1\r\nHost: {to}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    stream.write_all(request.as_bytes())?;
    let mut answers = BufReader::new(stream.try_clone()?);
    upgraded(&mut answers, &key)?;
    // On the handle that reads: on Windows each handle of a socket has a timeout of its own, which a clone takes along.
    answers.get_ref().set_read_timeout(None)?;
    let sender = Sender {
        stream: Arc::new(Mutex::new(stream)),
    };
    let receiver = Receiver {
        stream: answers,
        sender: sender.clone(),
    };
    Ok((sender, receiver))
}

/// Reads the head of the answer, and is content when it is the agreement to a WebSocket for `key`.
fn upgraded(answers: &mut impl BufRead, key: &str) -> Result<()> {
    let mut head = answers.take(MAX_HEAD);
    let mut line = || {
        let mut line = String::new();
        head.read_line(&mut line)?;
        let line = line.strip_suffix("\r\n").map(str::to_string);
        line.ok_or_else(|| broken("the answer has no end"))
    };
    if line()?.split(' ').nth(1) != Some("101") {
        return Err(broken("not a WebSocket"));
    }
    let (mut upgrade, mut connection, mut agreed) = (false, false, false);
    loop {
        let line = line()?;
        if line.is_empty() {
            let all = upgrade && connection && agreed;
            return all
                .then_some(())
                .ok_or(broken("not a WebSocket for this key"));
        }
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let has = |word: &str| {
            value
                .split(',')
                .any(|v| v.trim().eq_ignore_ascii_case(word))
        };
        match name.to_ascii_lowercase().as_str() {
            "upgrade" => upgrade |= has("websocket"),
            "connection" => connection |= has("upgrade"),
            "sec-websocket-accept" => agreed |= value.trim() == accept(key),
            _ => {}
        }
    }
}

impl Sender {
    /// One message.
    pub fn send(&self, message: &[u8]) -> Result<()> {
        self.frame(BINARY, message)
    }

    fn frame(&self, kind: u8, data: &[u8]) -> Result<()> {
        let mask = (crate::random() as u32).to_be_bytes();
        let frame = frame(kind, data, Some(mask));
        let mut stream = self.stream.lock().unwrap_or_else(PoisonError::into_inner);
        let sent = stream.write_all(&frame);
        if sent.is_err() {
            // Part of a frame may be out, and nothing can follow that.
            let _ = stream.shutdown(Shutdown::Both);
        }
        sent
    }

    /// Ends the connection, and with it the wait of the [`Receiver`].
    pub fn close(&self) {
        // 1000: all is well.
        let _ = self.frame(CLOSE, &1000u16.to_be_bytes());
        let stream = self.stream.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = stream.shutdown(Shutdown::Both);
    }
}

impl Receiver {
    /// The next message. An error is the end of the connection.
    pub fn message(&mut self) -> Result<Vec<u8>> {
        let mut message: Option<Vec<u8>> = None;
        loop {
            let so_far = message.as_ref().map_or(0, Vec::len);
            let (last, kind, data) = read(&mut self.stream, MAX_MESSAGE - so_far)?;
            match (kind, &mut message) {
                (PING, _) => self.sender.frame(PONG, &data)?,
                (PONG, _) => {}
                (CLOSE, _) => return Err(ErrorKind::ConnectionAborted.into()),
                (TEXT | BINARY, None) if last => return Ok(data),
                (TEXT | BINARY, None) => message = Some(data),
                (CONTINUED, Some(begun)) => {
                    begun.extend(data);
                    if last {
                        return Ok(message.unwrap_or_default());
                    }
                }
                _ => return Err(broken("a frame out of turn")),
            }
        }
    }
}

fn frame(kind: u8, data: &[u8], mask: Option<[u8; 4]>) -> Vec<u8> {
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
    base64(&sha1(
        format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes(),
    ))
}

/// Good for that answer and nothing else today.
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut whole = data.to_vec();
    whole.push(0x80);
    whole.resize(whole.len().next_multiple_of(64), 0);
    if whole.len() - data.len() < 9 {
        whole.resize(whole.len() + 64, 0);
    }
    let end = whole.len() - 8;
    whole[end..].copy_from_slice(&(data.len() as u64 * 8).to_be_bytes());
    let mut h: [u32; 5] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0];
    for block in whole.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (w, bytes) in w.iter_mut().zip(block.as_chunks::<4>().0) {
            *w = u32::from_be_bytes(*bytes);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, w) in w.iter().enumerate() {
            let (f, k) = match i {
                0..20 => (b & c | !b & d, 0x5a827999),
                20..40 => (b ^ c ^ d, 0x6ed9eba1),
                40..60 => (b & c | b & d | c & d, 0x8f1bbcdc),
                _ => (b ^ c ^ d, 0xca62c1d6u32),
            };
            let next = [a.rotate_left(5), f, e, k, *w];
            let next = next.into_iter().fold(0, u32::wrapping_add);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, next);
        }
        for (h, v) in h.iter_mut().zip([a, b, c, d, e]) {
            *h = h.wrapping_add(v);
        }
    }
    let mut out = [0; 20];
    for (out, h) in out.as_chunks_mut::<4>().0.iter_mut().zip(h) {
        *out = h.to_be_bytes();
    }
    out
}

fn base64(data: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for three in data.chunks(3) {
        let bits = (0..3).fold(0, |bits, i| {
            bits << 8 | usize::from(three.get(i).copied().unwrap_or(0))
        });
        for digit in 0..4 {
            out.push(if digit <= three.len() {
                DIGITS[bits >> (18 - 6 * digit) & 63].into()
            } else {
                '='
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::socket as server;
    use std::net::TcpListener;

    fn listener() -> (TcpListener, SocketAddr) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        (listener, at)
    }

    #[test]
    fn the_answer_to_a_key_is_the_standards() {
        // The example of RFC 6455, section 1.3.
        assert_eq!(
            accept("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
        // FIPS 180's, and one on each side of a block's end.
        let hex = |data: &[u8]| {
            let digits = sha1(data).map(|b| format!("{b:02x}"));
            digits.concat()
        };
        assert_eq!(hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        let two = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        assert_eq!(hex(two), "84983e441c3bd26ebaae4aa1f95129e5e54670f1");
        for (data, text) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v")] {
            assert_eq!(base64(data.as_bytes()), text);
        }
    }

    #[test]
    fn messages_of_every_length_go_both_ways() {
        let (listener, at) = listener();
        let server = std::thread::spawn(move || {
            let mut client = server::agree(&listener);
            for _ in 0..4 {
                let message = client.message().unwrap();
                client.send(&message);
            }
            client.send(&vec![7; 70_000]);
        });
        let (sender, mut receiver) = connect(at).unwrap();
        for length in [0, 125, 126, 60_000] {
            let message: Vec<u8> = (0..length).map(|i| i as u8).collect();
            sender.send(&message).unwrap();
            assert_eq!(receiver.message().unwrap(), message);
        }
        assert_eq!(receiver.message().unwrap(), vec![7; 70_000]);
        server.join().unwrap();
        assert!(receiver.message().is_err());
    }

    #[test]
    fn a_message_in_pieces_is_put_together_and_a_ping_is_answered() {
        let (listener, at) = listener();
        let server = std::thread::spawn(move || {
            let mut client = server::agree(&listener);
            client.raw(b"\x02\x02ab\x89\x02hi\x00\x01c\x80\x01d");
            assert_eq!(client.frame(), Some((PONG, b"hi".to_vec())));
            // One that continues nothing.
            client.raw(b"\x80\x01x");
        });
        let (_sender, mut receiver) = connect(at).unwrap();
        assert_eq!(receiver.message().unwrap(), b"abcd");
        assert!(receiver.message().is_err());
        server.join().unwrap();
    }

    #[test]
    fn a_server_that_says_nothing_for_a_while_is_waited_for() {
        let (listener, at) = listener();
        let server = std::thread::spawn(move || {
            let mut client = server::agree(&listener);
            // Longer than any part of the server's agreement may take. A Roon Server is silent for just as long between
            // two pings.
            std::thread::sleep(WAIT + Duration::from_millis(500));
            client.send(b"late");
        });
        let (_sender, mut receiver) = connect(at).unwrap();
        assert_eq!(receiver.message().unwrap(), b"late");
        server.join().unwrap();
    }

    #[test]
    fn frames_that_are_not_allowed_are_refused() {
        let refused: [&[u8]; 5] = [
            b"\xc2\x01x",
            b"\x82\x81\x00\x00\x00\x00x",
            b"\x09\x00",
            b"\x89\x7e\x00\x7e",
            b"\x82\x7f\x7f\xff\xff\xff\xff\xff\xff\xff",
        ];
        for frame in refused {
            let e = read(&mut &*frame, MAX_MESSAGE).unwrap_err();
            assert_eq!(e.kind(), ErrorKind::InvalidData, "{frame:?}");
        }
        assert!(read(&mut b"\x82\x05abcde".as_slice(), 5).is_ok());
        assert!(read(&mut b"\x82\x05abcde".as_slice(), 4).is_err());
    }

    #[test]
    fn closing_ends_the_wait_at_once() {
        let (listener, at) = listener();
        let server = std::thread::spawn(move || {
            let mut client = server::agree(&listener);
            // It is told, and answers nothing.
            assert_eq!(client.frame(), Some((CLOSE, vec![3, 232])));
            assert_eq!(client.frame(), None);
        });
        let (sender, mut receiver) = connect(at).unwrap();
        let waiting = std::thread::spawn(move || receiver.message().is_err());
        std::thread::sleep(Duration::from_millis(50));
        let began = std::time::Instant::now();
        sender.close();
        assert!(waiting.join().unwrap());
        assert!(began.elapsed() < Duration::from_secs(5));
        assert!(sender.send(b"x").is_err());
        server.join().unwrap();
    }

    #[test]
    fn another_kind_of_server_is_refused() {
        let accept = accept("key");
        let accept = format!("Sec-WebSocket-Accept: {accept}\r\n");
        let (upgrade, connection) = ("UPGRADE: WebSocket\r\n", "connection: x, upgrade\r\n");
        let answer = |status: &str, headers: &[&str]| {
            let answer = format!("HTTP/1.1 {status} X\r\n{}\r\n", headers.concat());
            upgraded(&mut answer.as_bytes(), "key").is_ok()
        };
        assert!(answer("101", &[upgrade, connection, &accept]));
        assert!(!answer("404", &[upgrade, connection, &accept]));
        assert!(!answer("101", &[connection, &accept]));
        assert!(!answer("101", &[upgrade, &accept]));
        assert!(!answer("101", &[upgrade, connection]));
        assert!(!answer("101", &["Upgrade: other\r\n", connection, &accept]));
        let other = "Sec-WebSocket-Accept: x\r\n";
        assert!(!answer("101", &[upgrade, connection, other]));
        assert!(upgraded(&mut "HTTP/1.1 101 X\r\nUpgrade".as_bytes(), "key").is_err());
        assert!(upgraded(&mut "".as_bytes(), "key").is_err());
    }
}

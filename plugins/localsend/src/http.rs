//! HTTP/1.1 as far as the protocol needs it, over TLS or without. `std` has none, and an engine for it would be many times
//! the size of this plug-in.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Result, Write};
use std::net::{Shutdown, TcpStream};
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rustls::{ClientConnection, ServerConnection, StreamOwned};

/// Bytes of a request's or an answer's first lines.
const MAX_HEAD: u64 = 32 << 10;

/// A connection that [`Stop`] has too. They share it: a second handle by `try_clone` just after `connect_timeout` is at
/// times not connected for Windows, and with it nothing can be ended.
#[derive(Clone, Debug)]
pub struct Tcp(Arc<TcpStream>);

impl From<TcpStream> for Tcp {
    fn from(tcp: TcpStream) -> Tcp {
        Tcp(Arc::new(tcp))
    }
}

impl Deref for Tcp {
    type Target = TcpStream;

    fn deref(&self) -> &TcpStream {
        &self.0
    }
}

impl Read for Tcp {
    fn read(&mut self, into: &mut [u8]) -> Result<usize> {
        (&*self.0).read(into)
    }
}

impl Write for Tcp {
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        (&*self.0).write(bytes)
    }

    fn flush(&mut self) -> Result<()> {
        (&*self.0).flush()
    }
}

pub enum Conn {
    Plain(Tcp),
    Client(Box<StreamOwned<ClientConnection, Tcp>>),
    Server(Box<StreamOwned<ServerConnection, Tcp>>),
}

/// Reads ahead, so what comes after the first lines is not lost.
pub type Wire = BufReader<Conn>;

impl Conn {
    pub fn tcp(&self) -> &Tcp {
        match self {
            Conn::Plain(tcp) => tcp,
            Conn::Client(tls) => &tls.sock,
            Conn::Server(tls) => &tls.sock,
        }
    }

    /// The certificate the other side showed, once it said something.
    pub fn certificate(&self) -> Option<&[u8]> {
        let shown = match self {
            Conn::Plain(_) => None,
            Conn::Client(tls) => tls.conn.peer_certificates(),
            Conn::Server(tls) => tls.conn.peer_certificates(),
        };
        Some(shown?.first()?)
    }

    /// Whether the other side has left, while it is this side's turn to speak.
    pub fn gone(&mut self) -> bool {
        if self.tcp().set_nonblocking(true).is_err() {
            return true;
        }
        let gone = match self {
            Conn::Plain(tcp) => came(tcp.peek(&mut [0])),
            Conn::Client(tls) => {
                let read = came(tls.conn.read_tls(&mut tls.sock));
                let state = tls.conn.process_new_packets();
                read || state.map_or(true, |state| state.peer_has_closed())
            }
            Conn::Server(tls) => {
                let read = came(tls.conn.read_tls(&mut tls.sock));
                let state = tls.conn.process_new_packets();
                read || state.map_or(true, |state| state.peer_has_closed())
            }
        };
        self.tcp().set_nonblocking(false).is_err() || gone
    }
}

/// Whether what a look at a connection gave means its end.
fn came(read: Result<usize>) -> bool {
    match read {
        Ok(length) => length == 0,
        Err(e) => e.kind() != ErrorKind::WouldBlock,
    }
}

impl Read for Conn {
    fn read(&mut self, into: &mut [u8]) -> Result<usize> {
        match self {
            Conn::Plain(tcp) => tcp.read(into),
            Conn::Client(tls) => tls.read(into),
            Conn::Server(tls) => tls.read(into),
        }
    }
}

impl Write for Conn {
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        match self {
            Conn::Plain(tcp) => tcp.write(bytes),
            Conn::Client(tls) => tls.write(bytes),
            Conn::Server(tls) => tls.write(bytes),
        }
    }

    fn flush(&mut self) -> Result<()> {
        match self {
            Conn::Plain(tcp) => tcp.flush(),
            Conn::Client(tls) => tls.flush(),
            Conn::Server(tls) => tls.flush(),
        }
    }
}

/// Ends connections from another thread, whatever they wait for: those it has, and any it is given after.
#[derive(Debug, Default)]
pub struct Stop {
    stopped: AtomicBool,
    given: AtomicU64,
    holds: Mutex<Vec<(u64, Tcp)>>,
}

impl Stop {
    fn holds(&self) -> MutexGuard<'_, Vec<(u64, Tcp)>> {
        self.holds.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn stop(&self) {
        let mut holds = self.holds();
        self.stopped.store(true, Ordering::Release);
        for (_, tcp) in holds.drain(..) {
            let _ = tcp.shutdown(Shutdown::Both);
        }
    }

    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    /// Has the connection until the answer is dropped. An error when it is stopped already.
    pub fn hold(self: &Arc<Stop>, tcp: &Tcp) -> Result<Held> {
        let mut holds = self.holds();
        if self.stopped() {
            return Err(ErrorKind::ConnectionAborted.into());
        }
        let number = self.given.fetch_add(1, Ordering::Relaxed);
        holds.push((number, tcp.clone()));
        Ok(Held(self.clone(), number))
    }
}

/// The connection is shared, and as long as there is one it is not closed.
#[derive(Debug)]
pub struct Held(Arc<Stop>, u64);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.holds().retain(|(number, _)| *number != self.1);
    }
}

/// The first line's three parts, and the headers with their names in small letters.
#[derive(Debug, PartialEq, Eq)]
pub struct Head {
    pub first: [String; 3],
    headers: Vec<(String, String)>,
}

fn bad(why: &'static str) -> Error {
    Error::new(ErrorKind::InvalidData, why)
}

impl Head {
    /// None when the other side is done.
    pub fn read(from: &mut impl BufRead) -> Result<Option<Head>> {
        let mut from = from.take(MAX_HEAD);
        let mut line = |first: bool| -> Result<Option<String>> {
            let mut line = Vec::new();
            from.read_until(b'\n', &mut line)?;
            if first && line.is_empty() {
                return Ok(None);
            }
            if line.pop() != Some(b'\n') {
                return Err(bad("cut off"));
            }
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            String::from_utf8(line)
                .map(Some)
                .map_err(|_| bad("not a text"))
        };
        let Some(first) = line(true)? else {
            return Ok(None);
        };
        let mut words = first.splitn(3, ' ').map(String::from);
        let mut word = || words.next().unwrap_or_default();
        let first = [word(), word(), word()];
        let mut headers = Vec::new();
        while let Some(line) = line(false)?.filter(|line| !line.is_empty()) {
            let (name, value) = line.split_once(':').ok_or(bad("not a header"))?;
            headers.push((name.to_ascii_lowercase(), value.trim().into()));
        }
        Ok(Some(Head { first, headers }))
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(n, _)| n == name)?;
        Some(&found.1)
    }

    fn says(&self, name: &str, what: &str) -> bool {
        let value = self.header(name).unwrap_or_default();
        value
            .split(',')
            .any(|v| v.trim().eq_ignore_ascii_case(what))
    }

    /// Whether this is the last on its connection.
    pub fn last(&self) -> bool {
        let old = self.first.iter().any(|word| word == "HTTP/1.0");
        self.says("connection", "close") || old && !self.says("connection", "keep-alive")
    }

    /// Whether the other side sends its body only once it is told to go on.
    pub fn waits(&self) -> bool {
        self.says("expect", "100-continue")
    }

    pub fn length(&self) -> Result<Length> {
        if self.header("transfer-encoding").is_some() {
            return match self.says("transfer-encoding", "chunked") {
                true => Ok(Length::Chunked),
                false => Err(bad("an unknown encoding")),
            };
        }
        let mut all = self.headers.iter().filter(|(n, _)| n == "content-length");
        match (all.next(), all.next()) {
            (None, _) => Ok(Length::None),
            (Some((_, length)), None) if length.bytes().all(|b| b.is_ascii_digit()) => {
                let length = length.parse().map_err(|_| bad("a length"))?;
                Ok(Length::Fixed(length))
            }
            _ => Err(bad("a length")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Length {
    /// Nothing is said of a body.
    None,
    Fixed(u64),
    Chunked,
}

/// A request's or an answer's body, to its end and no further.
pub struct Body<'a, R> {
    from: &'a mut R,
    /// Of this chunk, or of all.
    left: u64,
    chunked: bool,
    done: bool,
}

impl<'a, R: BufRead> Body<'a, R> {
    pub fn new(from: &'a mut R, length: Length) -> Body<'a, R> {
        let left = match length {
            Length::Fixed(length) => length,
            _ => 0,
        };
        Body {
            from,
            left,
            chunked: length == Length::Chunked,
            done: length != Length::Chunked && left == 0,
        }
    }

    /// The whole of it, when it is no more than `max` bytes.
    pub fn all(mut self, max: usize) -> Result<Vec<u8>> {
        let mut all = Vec::new();
        (&mut self).take(max as u64 + 1).read_to_end(&mut all)?;
        if all.len() > max {
            return Err(bad("too long"));
        }
        Ok(all)
    }

    fn line(&mut self) -> Result<String> {
        let mut line = Vec::new();
        self.from.take(1024).read_until(b'\n', &mut line)?;
        if line.last() != Some(&b'\n') {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        let line = String::from_utf8(line).map_err(|_| bad("not a text"))?;
        Ok(line.trim().into())
    }

    /// The next chunk's length. After the last chunk there may be headers, which nobody here needs.
    fn next(&mut self) -> Result<()> {
        let line = self.line()?;
        let length = line.split(';').next().unwrap_or_default().trim();
        let digits = !length.is_empty() && length.bytes().all(|b| b.is_ascii_hexdigit());
        let length = u64::from_str_radix(length, 16).ok().filter(|_| digits);
        self.left = length.ok_or(bad("a chunk"))?;
        if self.left == 0 {
            for _ in 0..64 {
                if self.line()?.is_empty() {
                    self.done = true;
                    return Ok(());
                }
            }
            return Err(bad("too many headers"));
        }
        Ok(())
    }
}

impl<R: BufRead> Read for Body<'_, R> {
    fn read(&mut self, into: &mut [u8]) -> Result<usize> {
        if self.chunked && self.left == 0 && !self.done {
            self.next()?;
        }
        if self.done || into.is_empty() {
            return Ok(0);
        }
        let room = usize::try_from(self.left).map_or(into.len(), |left| left.min(into.len()));
        let came = self.from.read(&mut into[..room])?;
        if came == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        self.left -= came as u64;
        if self.left == 0 {
            if !self.chunked {
                self.done = true;
            } else if !self.line()?.is_empty() {
                return Err(bad("a chunk"));
            }
        }
        Ok(came)
    }
}

/// The path of a request's address and what it asks for.
pub fn address(target: &str) -> (&str, BTreeMap<String, String>) {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let pair = |pair: &str| {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        (decode(name), decode(value))
    };
    let all = query.split('&').filter(|p| !p.is_empty()).map(pair);
    (path, all.collect())
}

fn decode(text: &str) -> String {
    let (mut out, bytes) = (Vec::new(), text.as_bytes());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let code = bytes.get(at + 1..at + 3).filter(|_| byte == b'%');
        let code =
            code.and_then(|code| u8::from_str_radix(std::str::from_utf8(code).ok()?, 16).ok());
        at += if code.is_some() { 3 } else { 1 };
        out.push(code.unwrap_or(if byte == b'+' { b' ' } else { byte }));
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A value for an address.
pub fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte.into())
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(text: &str) -> Result<Option<Head>> {
        Head::read(&mut text.as_bytes())
    }

    fn body(text: &str, length: Length) -> Result<String> {
        let mut from = text.as_bytes();
        let all = Body::new(&mut from, length).all(100)?;
        assert!(from.is_empty() || from == b"next", "{from:?}");
        Ok(String::from_utf8(all).unwrap())
    }

    /// Many at once, for Windows took a second handle of about one in fifty for not connected.
    #[test]
    fn whoever_is_stopped_is_gone_for_the_other_side() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let (threads, times) = (16, 20);
        let other = std::thread::spawn(move || {
            let visit = |tcp: Result<TcpStream>| {
                std::thread::spawn(move || {
                    let mut tcp = tcp.unwrap();
                    let limit = std::time::Duration::from_secs(20);
                    tcp.set_read_timeout(Some(limit)).unwrap();
                    assert_eq!(tcp.read(&mut [0]).unwrap(), 0, "it was left waiting");
                })
            };
            let all: Vec<_> = listener
                .incoming()
                .take(threads * times)
                .map(visit)
                .collect();
            all.into_iter().filter_map(|t| t.join().err()).count()
        });
        let one = move || {
            let limit = std::time::Duration::from_secs(10);
            let connect = |_| {
                let tcp = Tcp::from(TcpStream::connect_timeout(&at, limit).unwrap());
                let stop = Arc::new(Stop::default());
                let held = stop.hold(&tcp).unwrap();
                stop.stop();
                // The program has it for longer than it takes to end it.
                (tcp, held)
            };
            (0..times).map(connect).collect::<Vec<_>>()
        };
        let all: Vec<_> = (0..threads).map(|_| std::thread::spawn(one)).collect();
        let _kept: Vec<_> = all.into_iter().map(|t| t.join().unwrap()).collect();
        assert_eq!(other.join().unwrap(), 0);
    }

    #[test]
    fn the_first_lines_are_read_and_no_more() {
        let mut from = b"POST /a?b HTTP/1.1\r\nHost: x\r\nCONTENT-Length: 3\r\n\r\nabc".as_slice();
        let head = Head::read(&mut from).unwrap().unwrap();
        assert_eq!(from, b"abc");
        assert_eq!(head.first, ["POST", "/a?b", "HTTP/1.1"]);
        assert_eq!(head.header("host"), Some("x"));
        assert_eq!(head.length().unwrap(), Length::Fixed(3));
        assert!(!head.last() && !head.waits());
        let answer = super::Head::read(&mut "HTTP/1.1 204 No Content\n\n".as_bytes());
        assert_eq!(answer.unwrap().unwrap().first[1], "204");
        assert!(head_of("HTTP/1.0 200 OK\r\n\r\n").last());
        assert!(head_of("GET / HTTP/1.1\r\nConnection: x, Close\r\n\r\n").last());
    }

    fn head_of(text: &str) -> Head {
        head(text).unwrap().unwrap()
    }

    #[test]
    fn what_is_not_http_is_refused() {
        assert_eq!(head("").unwrap(), None);
        for text in ["GET / HTTP/1.1\r\n", "GET", "GET / H\r\nno header\r\n\r\n"] {
            assert!(head(text).is_err(), "{text:?}");
        }
        assert!(head(&format!("GET /{} H\r\n\r\n", "a".repeat(40_000))).is_err());
        for lines in [
            "Content-Length: -1",
            "Content-Length: +1",
            "Content-Length: 1\r\nContent-Length: 2",
            "Transfer-Encoding: gzip",
            "Content-Length: 99999999999999999999999",
        ] {
            let head = head_of(&format!("POST / HTTP/1.1\r\n{lines}\r\n\r\n"));
            assert!(head.length().is_err(), "{lines}");
        }
    }

    #[test]
    fn a_body_ends_where_it_says() {
        assert_eq!(body("abcnext", Length::Fixed(3)).unwrap(), "abc");
        assert_eq!(body("next", Length::None).unwrap(), "");
        let chunks = "3\r\nabc\r\nA;x=1\r\n0123456789\r\n0\r\nMore: 1\r\n\r\nnext";
        assert_eq!(body(chunks, Length::Chunked).unwrap(), "abc0123456789");
        assert_eq!(body("0\r\n\r\nnext", Length::Chunked).unwrap(), "");
        let long = "a".repeat(101);
        assert!(Body::new(&mut long.as_bytes(), Length::Fixed(101))
            .all(100)
            .is_err());
    }

    #[test]
    fn a_body_that_stops_short_is_an_error() {
        for text in [
            "",
            "3\r\nab",
            "3\r\nabc",
            "3\r\nabcd\r\n",
            "x\r\n",
            "\r\n",
            "3\r\nabc\r\n",
            "+3\r\nabc\r\n0\r\n\r\n",
        ] {
            let read = Body::new(&mut text.as_bytes(), Length::Chunked).all(100);
            assert!(read.is_err(), "{text:?}");
        }
        assert!(Body::new(&mut "ab".as_bytes(), Length::Fixed(3))
            .all(100)
            .is_err());
    }

    #[test]
    fn an_address_gives_what_was_written_into_it() {
        let value = "a b&c=d%/键+";
        let target = format!("/x?token={}&empty&pin=1%2", encode(value));
        let (path, all) = address(&target);
        assert_eq!((path, all["token"].as_str()), ("/x", value));
        assert_eq!((all["empty"].as_str(), all["pin"].as_str()), ("", "1%2"));
        assert!(address("/x").1.is_empty());
    }
}

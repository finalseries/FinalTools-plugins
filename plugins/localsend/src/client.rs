//! Speaking to another device: one request after the other, over one connection as long as it lasts.

use std::io::{BufReader, ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::ServerName;
use rustls::{ClientConnection, StreamOwned};
use socket2::{SockRef, TcpKeepalive};

use crate::http::{Body, Conn, Head, Held, Stop, Tcp, Wire};
use crate::proto::BASE;
use crate::tls::{fingerprint, is_another, Identity};

/// For a connection, and for the next bytes to go or to come.
const CONNECT: Duration = Duration::from_secs(4);
const MOVE: Duration = Duration::from_secs(60);
/// For what the other device still says when it stopped listening.
const LAST: Duration = Duration::from_secs(2);
/// Bytes of an answer.
const MAX_ANSWER: usize = 16 << 20;
/// Bytes of a file that go at once.
pub const PIECE: usize = 256 << 10;

/// Where a device listens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Address {
    pub ip: IpAddr,
    pub port: u16,
    pub secure: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Unreachable,
    /// Another device is there now.
    Another,
    /// The connection ended.
    Broken,
    /// What was to be sent could not be read, or is not what it was.
    Changed,
}

/// What goes with a request.
pub enum Load<'a> {
    Nothing,
    // Release the request after writing it, even if a person takes a long time to answer.
    Json(Vec<u8>),
    /// So many bytes, and who is told how many of them went.
    File(&'a mut dyn Read, u64, &'a mut dyn FnMut(u64)),
}

#[derive(Debug)]
pub struct Answer {
    pub status: u16,
    pub body: Vec<u8>,
}

pub struct Client {
    at: Address,
    only: Option<String>,
    identity: Identity,
    stop: Arc<Stop>,
    open: Option<(Wire, Held)>,
    /// The fingerprint of who is there; none without TLS.
    pub who: Option<String>,
}

/// Has the system notice when the other device is gone without a word, as a phone is that leaves the network.
pub fn keep_alive(tcp: &TcpStream) {
    let often = TcpKeepalive::new()
        .with_time(Duration::from_secs(20))
        .with_interval(Duration::from_secs(5));
    let _ = SockRef::from(tcp).set_tcp_keepalive(&often);
    let _ = tcp.set_nodelay(true);
}

impl Client {
    /// With `only`, nothing is said to a device of another fingerprint.
    pub fn new(identity: &Identity, at: Address, only: Option<&str>, stop: Arc<Stop>) -> Client {
        Client {
            at,
            only: only.map(Into::into),
            identity: identity.clone(),
            stop,
            open: None,
            who: None,
        }
    }

    fn connect(&mut self) -> Result<&mut (Wire, Held), Failure> {
        let at = SocketAddr::new(self.at.ip, self.at.port);
        let tcp = TcpStream::connect_timeout(&at, CONNECT).map_err(|_| Failure::Unreachable)?;
        let mut tcp = Tcp::from(tcp);
        let held = self.stop.hold(&tcp).map_err(|_| Failure::Broken)?;
        keep_alive(&tcp);
        let limits = tcp.set_read_timeout(Some(CONNECT));
        limits
            .and_then(|()| tcp.set_write_timeout(Some(MOVE)))
            .map_err(|_| Failure::Broken)?;
        let conn = if self.at.secure {
            let config = self.identity.client(self.only.as_deref());
            let config = config.ok_or(Failure::Broken)?;
            let name = ServerName::IpAddress(self.at.ip.into());
            let mut tls = ClientConnection::new(config, name).map_err(|_| Failure::Broken)?;
            while tls.is_handshaking() {
                tls.complete_io(&mut tcp)
                    .map_err(|e| match is_another(&e) {
                        true => Failure::Another,
                        false => Failure::Broken,
                    })?;
            }
            Conn::Client(Box::new(StreamOwned::new(tls, tcp)))
        } else {
            Conn::Plain(tcp)
        };
        self.who = conn.certificate().map(fingerprint);
        let wire = BufReader::with_capacity(16 << 10, conn);
        Ok(self.open.insert((wire, held)))
    }

    /// `patience` is how long the device may take before it answers; none for as long as it wants, for it asks a person.
    pub fn ask(
        &mut self,
        path: &str,
        load: Load,
        patience: Option<Duration>,
    ) -> Result<Answer, Failure> {
        let at = self.at;
        let (wire, _) = match &mut self.open {
            Some(open) => open,
            None => self.connect()?,
        };
        let answer = exchange(wire, at, path, load, patience);
        if !matches!(answer, Ok((_, false))) {
            self.open = None;
        }
        Ok(answer?.0)
    }
}

/// The answer, and whether it is the last on this connection.
fn exchange(
    wire: &mut Wire,
    at: Address,
    path: &str,
    load: Load,
    patience: Option<Duration>,
) -> Result<(Answer, bool), Failure> {
    let (kind, length) = match &load {
        Load::Nothing => ("", 0),
        Load::Json(text) => ("Content-Type: application/json\r\n", text.len() as u64),
        Load::File(_, length, _) => ("Content-Type: application/octet-stream\r\n", *length),
    };
    let host = SocketAddr::new(at.ip, at.port);
    let head = format!(
        "POST {BASE}{path} HTTP/1.1\r\nHost: {host}\r\n{kind}Content-Length: {length}\r\n\r\n"
    );
    let to = wire.get_mut();
    let mut sent = to.write_all(head.as_bytes());
    match load {
        Load::Nothing => {}
        Load::Json(text) => sent = sent.and_then(|()| to.write_all(&text)),
        Load::File(from, mut left, tell) => {
            let mut piece = vec![0; left.min(PIECE as u64) as usize];
            while left > 0 && sent.is_ok() {
                let most = piece.len().min(usize::try_from(left).unwrap_or(PIECE));
                let read = from.read(&mut piece[..most]).unwrap_or(0);
                if read == 0 {
                    // It cannot be said that the rest does not come, but by ending the connection.
                    return Err(Failure::Changed);
                }
                sent = to.write_all(&piece[..read]);
                left -= read as u64;
                tell(read as u64);
            }
        }
    }
    let sent = sent.and_then(|()| to.flush());
    // One that takes no more may have said why.
    let patience = if sent.is_ok() { patience } else { Some(LAST) };
    let broken = |_| Failure::Broken;
    to.tcp().set_read_timeout(patience).map_err(broken)?;
    let mut head = loop {
        let head = Head::read(wire).map_err(broken)?.ok_or(Failure::Broken)?;
        // `100 Continue` and the like come before the answer.
        if !head.first[1].starts_with('1') {
            break head;
        }
    };
    wire.get_ref()
        .tcp()
        .set_read_timeout(Some(MOVE))
        .map_err(broken)?;
    let status = std::mem::take(&mut head.first[1]);
    let status = status.parse().map_err(|_| Failure::Broken)?;
    let length = head.length().map_err(broken)?;
    let mut last = head.last() || sent.is_err();
    let body = if matches!(status, 204 | 304) {
        Vec::new()
    } else if length == crate::http::Length::None {
        // It ends with the connection. Not every device says so in TLS before it closes that.
        last = true;
        let mut body = Vec::new();
        match wire.take(MAX_ANSWER as u64).read_to_end(&mut body) {
            Err(e) if e.kind() != ErrorKind::UnexpectedEof => return Err(Failure::Broken),
            _ => body,
        }
    } else {
        Body::new(wire, length).all(MAX_ANSWER).map_err(broken)?
    };
    Ok((Answer { status, body }, last))
}

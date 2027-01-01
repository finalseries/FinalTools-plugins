//! How a TV with Google Cast is spoken with: over TLS, each message with its length before it, in the form of a protocol
//! buffer with who says it, to whom, about what, and a text. Learned from the messages of `cast_channel.proto` in Chromium
//! (BSD) and from what a TV answered.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    ClientConfig, ClientConnection, DigitallySignedStruct, Error, SignatureScheme, StreamOwned,
};

/// Neither side takes a longer one.
const MOST: usize = 64 << 10;
/// A TV of this network answers in much less.
const CONNECTS: Duration = Duration::from_secs(4);
/// What cannot be sent within this is not going anywhere.
const SENDS: Duration = Duration::from_secs(5);
/// How long is waited for something to come before there is a look at what there is to say.
pub const TURN: Duration = Duration::from_millis(100);
/// Who this is, to the TV.
const OWN: &str = "sender-0";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub from: String,
    pub to: String,
    /// What it is about, which says how the text is meant.
    pub space: String,
    pub text: String,
}

fn number(mut n: usize, to: &mut Vec<u8>) {
    while n > 127 {
        to.push(n as u8 | 128);
        n >>= 7;
    }
    to.push(n as u8);
}

/// The number at the beginning of `from`, which goes on after it.
fn take(from: &mut &[u8]) -> Option<u64> {
    let mut n = 0u64;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = from.split_first()?;
        *from = rest;
        n |= u64::from(byte & 127) << shift;
        if byte < 128 {
            return Some(n);
        }
    }
    None
}

impl Message {
    fn write(&self) -> Vec<u8> {
        // The version, the first there is.
        let mut body = vec![8, 0];
        let mut text = |field: u8, text: &str| {
            body.push(field << 3 | 2);
            number(text.len(), &mut body);
            body.extend(text.bytes());
        };
        text(2, &self.from);
        text(3, &self.to);
        text(4, &self.space);
        text(6, &self.text);
        // That it is a text.
        body.extend([40, 0]);
        body
    }

    /// None for what is no message. One of bytes has no text.
    fn read(mut from: &[u8]) -> Option<Message> {
        let mut message = Message::default();
        while !from.is_empty() {
            let field = take(&mut from)?;
            let data = match field & 7 {
                0 => {
                    take(&mut from)?;
                    continue;
                }
                2 => {
                    let length = usize::try_from(take(&mut from)?).ok()?;
                    let (data, rest) = from.split_at_checked(length)?;
                    from = rest;
                    data
                }
                _ => return None,
            };
            let own = match field >> 3 {
                2 => &mut message.from,
                3 => &mut message.to,
                4 => &mut message.space,
                6 => &mut message.text,
                _ => continue,
            };
            *own = String::from_utf8(data.to_vec()).ok()?;
        }
        Some(message)
    }
}

/// What goes there and back. Not encrypted in tests.
pub trait Line: Read + Write + Send {}
impl<T: Read + Write + Send> Line for T {}

/// Makes a connection.
pub type Dial = Arc<dyn Fn(SocketAddr) -> io::Result<Box<dyn Line>> + Send + Sync>;

pub fn dial() -> Dial {
    Arc::new(|at| {
        let mut socket = plain(at)?;
        let wrong = |e| io::Error::new(ErrorKind::InvalidData, e);
        let mut tls = client(at).map_err(wrong)?;
        // A slow TV takes longer than a turn for its part of this.
        socket.set_read_timeout(Some(CONNECTS))?;
        while tls.is_handshaking() {
            tls.complete_io(&mut socket)?;
        }
        socket.set_read_timeout(Some(TURN))?;
        Ok(Box::new(StreamOwned::new(tls, socket)))
    })
}

pub fn plain(at: SocketAddr) -> io::Result<TcpStream> {
    let socket = TcpStream::connect_timeout(&at, CONNECTS)?;
    socket.set_nodelay(true)?;
    socket.set_write_timeout(Some(SENDS))?;
    socket.set_read_timeout(Some(TURN))?;
    Ok(socket)
}

fn client(at: SocketAddr) -> Result<ClientConnection, Error> {
    let config = ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Any))
        .with_no_client_auth();
    ClientConnection::new(Arc::new(config), ServerName::from(at.ip()))
}

/// As Home Assistant's: rustls calls it deprecated for having no key exchange that withstands a quantum computer.
#[allow(deprecated)]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// A TV makes its own certificate and changes it every other day, so there is nothing to compare it with. Whoever could pose as
/// it is in this network already, and would see what is on the TV anyway: the song, its cover and its words.
#[derive(Debug)]
struct Any;

impl ServerCertVerifier for Any {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let algorithms = provider().signature_verification_algorithms;
        verify_tls12_signature(message, certificate, signed, &algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let algorithms = provider().signature_verification_algorithms;
        verify_tls13_signature(message, certificate, signed, &algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// A connection, and what came of a message that is not whole yet.
pub struct Wire {
    line: Box<dyn Line>,
    came: Vec<u8>,
}

impl Wire {
    pub fn new(line: Box<dyn Line>) -> Wire {
        Wire { line, came: vec![] }
    }

    pub fn send(&mut self, to: &str, space: &str, text: String) -> io::Result<()> {
        let message = Message {
            from: OWN.into(),
            to: to.into(),
            space: space.into(),
            text,
        };
        self.pass(&message)
    }

    pub(super) fn pass(&mut self, message: &Message) -> io::Result<()> {
        let body = message.write();
        if body.len() > MOST {
            return Err(ErrorKind::InvalidInput.into());
        }
        let mut whole = (body.len() as u32).to_be_bytes().to_vec();
        whole.extend(body);
        self.line.write_all(&whole)?;
        self.line.flush()
    }

    /// What came, or nothing when that takes longer than a [`TURN`].
    pub fn hear(&mut self) -> io::Result<Option<Message>> {
        loop {
            if let Some((length, rest)) = self.came.split_first_chunk::<4>() {
                let length = u32::from_be_bytes(*length) as usize;
                if length > MOST {
                    return Err(ErrorKind::InvalidData.into());
                }
                if let Some(body) = rest.get(..length) {
                    let message = Message::read(body);
                    self.came.drain(..4 + length);
                    return match message {
                        Some(message) => Ok(Some(message)),
                        None => Err(ErrorKind::InvalidData.into()),
                    };
                }
            }
            let mut part = [0; 8192];
            match self.line.read(&mut part) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(length) => self.came.extend(&part[..length]),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Ok(None);
                }
                Err(e) => return Err(e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn a_slow_tv_has_longer_than_a_turn_to_begin() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let tv = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let read = socket.read(&mut [0; 4096]).unwrap();
            std::thread::sleep(TURN * 4);
            read
        });
        // It is waited for until it says that it goes, and not given up before.
        let wrong = dial()(at).err().unwrap().kind();
        assert!(!matches!(
            wrong,
            ErrorKind::TimedOut | ErrorKind::WouldBlock
        ));
        assert!(tv.join().unwrap() > 0);
    }

    fn message(text: &str) -> Message {
        Message {
            from: "receiver-0".into(),
            to: OWN.into(),
            space: "urn:x-cast:a".into(),
            text: text.into(),
        }
    }

    #[test]
    fn a_message_is_written_as_the_tv_reads_it() {
        let written = Message {
            from: "a".into(),
            to: "b".into(),
            space: "c".into(),
            text: "{}".into(),
        }
        .write();
        assert_eq!(
            written,
            b"\x08\0\x12\x01a\x1a\x01b\x22\x01c\x32\x02{}\x28\0"
        );
        let long = message(&"歌".repeat(100));
        assert_eq!(Message::read(&long.write()), Some(long));
    }

    #[test]
    fn what_is_new_in_a_message_is_passed_over_and_what_is_broken_is_none() {
        let mut more = message("a").write();
        // Bytes instead of a text, and two fields that came later.
        more.extend(b"\x3a\x02\xff\xfe\x40\x01\x48\xac\x02");
        assert_eq!(Message::read(&more), Some(message("a")));
        let whole = message("text").write();
        for length in 0..whole.len() {
            // It may end after a field, but is never another one.
            let read = Message::read(&whole[..length]);
            assert!(read.is_none_or(|m| m.text.is_empty() || m.text == "text"));
        }
        assert_eq!(Message::read(b"\x32\x02\xff\xff"), None);
        assert_eq!(Message::read(&[0xff; 12]), None);
    }

    #[test]
    fn messages_come_whole_however_they_are_cut() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut wire = Wire::new(Box::new(plain(listener.local_addr().unwrap()).unwrap()));
        let (mut far, _) = listener.accept().unwrap();
        far.set_nodelay(true).unwrap();
        assert_eq!(wire.hear().unwrap(), None);
        let framed = |m: &Message| {
            let body = m.write();
            [&(body.len() as u32).to_be_bytes()[..], &body].concat()
        };
        let two = [framed(&message("one")), framed(&message("two"))].concat();
        far.write_all(&two[..9]).unwrap();
        assert_eq!(wire.hear().unwrap(), None);
        far.write_all(&two[9..]).unwrap();
        assert_eq!(wire.hear().unwrap(), Some(message("one")));
        assert_eq!(wire.hear().unwrap(), Some(message("two")));
        // No more than either side takes.
        let long = wire.send("a", "b", "x".repeat(MOST));
        assert_eq!(long.unwrap_err().kind(), ErrorKind::InvalidInput);
        far.write_all(&[0xff; 8]).unwrap();
        assert_eq!(wire.hear().unwrap_err().kind(), ErrorKind::InvalidData);
    }
}

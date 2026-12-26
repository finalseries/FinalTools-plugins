//! The server's end of a WebSocket.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

const BINARY: u8 = 2;

/// One who connected.
pub struct Client {
    stream: BufReader<TcpStream>,
}

/// How long a test allows for the initial connection.
const LONG: Duration = Duration::from_secs(10);

/// Waits for the next to connect, and agrees.
pub fn agree(listener: &TcpListener) -> Client {
    listener.set_nonblocking(true).unwrap();
    let by = Instant::now() + LONG;
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(_) => assert!(Instant::now() < by, "nobody connects"),
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    stream.set_nonblocking(false).unwrap();
    // The hosted panel idles for 30 s before retiring. Its first keepalive only
    // comes after 10 s of silence, so a 10 s read timeout races that request.
    if cfg!(test) {
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
    }
    let mut stream = BufReader::new(stream);
    let mut key = String::new();
    loop {
        let mut line = String::new();
        assert_ne!(stream.read_line(&mut line).unwrap(), 0);
        if let Some(found) = line.strip_prefix("Sec-WebSocket-Key: ") {
            key = found.trim().into();
        }
        if line == "\r\n" {
            break;
        }
    }
    let accept = roon::socket::accept(&key);
    let head =
        format!("HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\nconnection: Upgrade\r\nsec-websocket-accept: {accept}\r\n\r\n");
    stream.get_mut().write_all(head.as_bytes()).unwrap();
    Client { stream }
}

impl Client {
    pub fn raw(&mut self, bytes: &[u8]) {
        self.stream.get_mut().write_all(bytes).unwrap();
    }

    pub fn send(&mut self, message: &[u8]) {
        let mut head = vec![0x80 | BINARY];
        match message.len() {
            length @ ..126 => head.push(length as u8),
            length @ ..0x1_0000 => {
                head.push(126);
                head.extend((length as u16).to_be_bytes());
            }
            length => {
                head.push(127);
                head.extend((length as u64).to_be_bytes());
            }
        }
        self.raw(&[&head, message].concat());
    }

    /// The next frame's kind and data; none at the end of the connection.
    pub fn frame(&mut self) -> Option<(u8, Vec<u8>)> {
        let mut two = [0; 2];
        use std::io::ErrorKind::{ConnectionAborted, ConnectionReset};
        match self.stream.read(&mut two[..1]) {
            Ok(0) => return None,
            Err(error) if matches!(error.kind(), ConnectionReset | ConnectionAborted) => {
                return None
            }
            Err(error) => panic!("waiting for a frame: {error}"),
            Ok(_) => self.stream.read_exact(&mut two[1..]).unwrap(),
        }
        assert_eq!(two[1] & 0x80, 0x80, "a client masks");
        let length = match two[1] & 0x7f {
            126 => {
                let mut length = [0; 2];
                self.stream.read_exact(&mut length).unwrap();
                u16::from_be_bytes(length).into()
            }
            127 => {
                let mut length = [0; 8];
                self.stream.read_exact(&mut length).unwrap();
                usize::try_from(u64::from_be_bytes(length)).unwrap()
            }
            length => usize::from(length),
        };
        assert!(
            length <= 16 * 1024 * 1024,
            "unexpected frame length {length}"
        );
        let mut mask = [0; 4];
        self.stream.read_exact(&mut mask).unwrap();
        let mut data = vec![0; length];
        self.stream.read_exact(&mut data).unwrap();
        for (i, d) in data.iter_mut().enumerate() {
            *d ^= mask[i % 4];
        }
        Some((two[0] & 0x0f, data))
    }

    /// The next message; none at the end of the connection.
    pub fn message(&mut self) -> Option<Vec<u8>> {
        match self.frame() {
            Some((BINARY, bytes)) => Some(bytes),
            Some((8, _)) | None => None,
            Some((kind, _)) => panic!("unexpected WebSocket frame {kind}"),
        }
    }
}

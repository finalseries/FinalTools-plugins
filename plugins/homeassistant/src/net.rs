//! One connection to Home Assistant, encrypted or not, that one thread reads and any thread writes to.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use lang::Text;
use rustls::ClientConnection;

use crate::address::{is_home, Address};
use crate::tls;

/// For each address of a computer to answer.
const REACH: Duration = Duration::from_secs(4);
/// For each part of what it says or is told, until [`Reader::patience`] says otherwise.
pub const WAIT: Duration = Duration::from_secs(10);

/// Why there is no connection, or not the one that was looked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Nobody knows the name.
    Name,
    /// HTTP to a computer on the internet: everybody on the way could read the key.
    Open,
    /// Nobody answers there.
    Silent,
    /// Windows does not trust its certificate, or it is another's.
    Certificate,
    /// Something answers, and it is no Home Assistant.
    Other,
    /// The connection ended in the middle.
    Lost,
    /// Home Assistant does not know the person any more.
    SignedOut,
}

impl Trouble {
    pub fn says(self) -> Text {
        match self {
            Trouble::Name => Text::new("找不到这个地址，看看有没有打错", "Couldn’t find this address. Check it for typos"),
            Trouble::Open => Text::new("外网要用 https 地址，用 http 的话登录信息会被别人看到", "Use an https address over the internet. With http, others could see your sign-in"),
            Trouble::Silent => Text::new("连不上，看看 Home Assistant 有没有开着、端口对不对（通常是 8123）", "Couldn’t connect. Check that Home Assistant is running and the port is right, usually 8123"),
            Trouble::Certificate => Text::new("它的 HTTPS 证书不受 Windows 信任，所以没有连接", "Couldn’t connect safely. Windows doesn’t trust its HTTPS certificate"),
            Trouble::Other => Text::new("这个地址上的不是 Home Assistant", "What’s at this address isn’t Home Assistant"),
            Trouble::Lost => Text::new("连接断了", "The connection was lost"),
            Trouble::SignedOut => Text::new("登录已失效，要重新登录", "Your sign-in has expired. Sign in again"),
        }
    }
}

impl From<io::Error> for Trouble {
    fn from(e: io::Error) -> Trouble {
        let tls = e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>());
        match (tls, e.kind()) {
            (Some(rustls::Error::InvalidCertificate(_)), _) => Trouble::Certificate,
            (Some(_), _) | (_, ErrorKind::InvalidData) => Trouble::Other,
            _ => Trouble::Lost,
        }
    }
}

struct Shared {
    stream: TcpStream,
    /// Without it nothing is encrypted. It is held for as long as something is written, so that all is in order.
    tls: Mutex<Option<ClientConnection>>,
}

impl Shared {
    fn tls(&self) -> MutexGuard<'_, Option<ClientConnection>> {
        self.tls.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The side that waits for what comes.
pub struct Reader {
    shared: Arc<Shared>,
    /// What came and was not read yet, from `at` on.
    came: Vec<u8>,
    at: usize,
}

#[derive(Clone)]
pub struct Writer(Arc<Shared>);

pub fn connect(to: &Address) -> Result<(Reader, Writer), Trouble> {
    let places = (to.host.as_str(), to.port).to_socket_addrs();
    let places: Vec<SocketAddr> = places.map_err(|_| Trouble::Name)?.collect();
    let known = !places.is_empty();
    let allowed = places.into_iter().filter(|p| to.secure || is_home(p.ip()));
    let mut trouble = if known { Trouble::Open } else { Trouble::Name };
    let mut stream = None;
    for place in allowed {
        match TcpStream::connect_timeout(&place, REACH) {
            Ok(there) => {
                stream = Some(there);
                break;
            }
            Err(_) => trouble = Trouble::Silent,
        }
    }
    let mut stream = stream.ok_or(trouble)?;
    let set = stream
        .set_nodelay(true)
        .and_then(|()| stream.set_read_timeout(Some(WAIT)))
        .and_then(|()| stream.set_write_timeout(Some(WAIT)));
    set.map_err(|_| Trouble::Lost)?;
    let tls = match to.secure {
        true => {
            let mut tls = tls::client(&to.host).ok_or(Trouble::Name)?;
            while tls.is_handshaking() {
                tls.complete_io(&mut stream)?;
            }
            Some(tls)
        }
        false => None,
    };
    let tls = Mutex::new(tls);
    let shared = Arc::new(Shared { stream, tls });
    let reader = Reader {
        shared: shared.clone(),
        came: Vec::new(),
        at: 0,
    };
    Ok((reader, Writer(shared)))
}

impl Reader {
    /// How long it waits for the next bytes.
    pub fn patience(&self, wait: Duration) -> io::Result<()> {
        self.shared.stream.set_read_timeout(Some(wait))
    }

    /// Waits for more; nothing is the end.
    fn fill(&mut self) -> io::Result<()> {
        (self.at, self.came) = (0, Vec::new());
        let mut raw = [0; 16 << 10];
        while self.came.is_empty() {
            // Nothing is held while it waits: others write meanwhile.
            let count = (&self.shared.stream).read(&mut raw)?;
            if count == 0 {
                return Ok(());
            }
            let mut raw = &raw[..count];
            let mut tls = self.shared.tls();
            let Some(tls) = tls.as_mut() else {
                self.came = raw.to_vec();
                return Ok(());
            };
            let mut over = false;
            while !raw.is_empty() && !over {
                over = tls.read_tls(&mut raw)? == 0;
                let state = tls.process_new_packets().map_err(io::Error::other)?;
                let old = self.came.len();
                self.came.resize(old + state.plaintext_bytes_to_read(), 0);
                tls.reader().read_exact(&mut self.came[old..])?;
                over |= state.peer_has_closed();
            }
            while tls.wants_write() {
                tls.write_tls(&mut &self.shared.stream)?;
            }
            if over {
                return Ok(());
            }
        }
        Ok(())
    }
}

impl Read for Reader {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        if self.at == self.came.len() {
            self.fill()?;
        }
        let count = to.len().min(self.came.len() - self.at);
        to[..count].copy_from_slice(&self.came[self.at..][..count]);
        self.at += count;
        Ok(count)
    }
}

impl Writer {
    /// All of it, or the connection is over: nothing can follow a part.
    pub fn send(&self, data: &[u8]) -> io::Result<()> {
        let sent = self.put(data);
        if sent.is_err() {
            self.end();
        }
        sent
    }

    fn put(&self, mut data: &[u8]) -> io::Result<()> {
        let mut out = &self.0.stream;
        let mut tls = self.0.tls();
        let Some(tls) = tls.as_mut() else {
            return out.write_all(data);
        };
        while !data.is_empty() {
            let taken = tls.writer().write(data)?;
            data = &data[taken..];
            while tls.wants_write() {
                if tls.write_tls(&mut out)? == 0 {
                    return Err(ErrorKind::WriteZero.into());
                }
            }
        }
        Ok(())
    }

    /// Ends the connection, and with it the wait of the [`Reader`].
    pub fn end(&self) {
        let _ = self.0.stream.shutdown(Shutdown::Both);
    }
}

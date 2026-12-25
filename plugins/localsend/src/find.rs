//! Who is there. Each device tells a multicast group that it is, and the others answer by a request of their own; where a
//! network does not pass that on, every address of it is asked.

use std::net::{Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use socket2::{Domain, Protocol, SockRef, Socket, Type};

use crate::client::Address;
use crate::hub::Hub;
use crate::proto::{Info, PORT};

const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 167);
/// How long after the one before each announcement goes: one is easily lost.
const BURST: [Duration; 3] = [
    Duration::from_millis(100),
    Duration::from_millis(500),
    Duration::from_millis(1500),
];
/// How often the socket's thread looks whether it is to end, and how often for another network.
const TURN: Duration = Duration::from_secs(2);
const NETWORKS: Duration = Duration::from_secs(20);
/// How long an address of the local network has to answer, and how many are asked at once.
const NEAR: Duration = Duration::from_millis(500);
const AT_ONCE: usize = 48;

/// This computer's addresses in the networks it is in.
pub fn addresses() -> Vec<Ipv4Addr> {
    let name = std::env::var("COMPUTERNAME").unwrap_or_default();
    let all = (name.as_str(), 0).to_socket_addrs();
    let of = |at: SocketAddr| match at {
        SocketAddr::V4(at) => Some(*at.ip()),
        SocketAddr::V6(_) => None,
    };
    let mut all: Vec<Ipv4Addr> = all.into_iter().flatten().filter_map(of).collect();
    all.retain(|ip| !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified());
    all.sort();
    all.dedup();
    all
}

/// Hears the others, and tells them of this one, until it is dropped.
pub struct Finder {
    socket: Arc<UdpSocket>,
    over: Arc<AtomicBool>,
}

impl Drop for Finder {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
    }
}

impl Finder {
    /// LocalSend's own program may be running too, so the port is shared.
    pub fn start(hub: &Arc<Hub>) -> std::io::Result<Finder> {
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        socket.set_reuse_address(true)?;
        socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, PORT)).into())?;
        let socket: UdpSocket = socket.into();
        socket.set_multicast_ttl_v4(1)?;
        socket.set_read_timeout(Some(TURN))?;
        let finder = Finder {
            socket: Arc::new(socket),
            over: Arc::default(),
        };
        let (socket, over, hub) = (finder.socket.clone(), finder.over.clone(), hub.clone());
        std::thread::spawn(move || listen(&hub, &socket, &over));
        Ok(finder)
    }

    /// Tells the others that this device is there, a few times.
    pub fn announce(&self, hub: &Arc<Hub>) {
        announce(hub, &self.socket, &self.over);
    }
}

fn announce(hub: &Arc<Hub>, socket: &Arc<UdpSocket>, over: &Arc<AtomicBool>) {
    let (hub, socket, over) = (hub.clone(), socket.clone(), over.clone());
    std::thread::spawn(move || {
        for wait in BURST {
            std::thread::sleep(wait);
            let Some(mut info) = hub.info().filter(|_| !over.load(Ordering::Relaxed)) else {
                return;
            };
            info.announce = Some(true);
            let text = serde_json::to_vec(&info).unwrap_or_default();
            // Out through each network: Windows would take one of them.
            for ip in addresses() {
                if SockRef::from(&*socket).set_multicast_if_v4(&ip).is_ok() {
                    let _ = socket.send_to(&text, (GROUP, PORT));
                }
            }
        }
    });
}

fn listen(hub: &Arc<Hub>, socket: &Arc<UdpSocket>, over: &Arc<AtomicBool>) {
    let mut joined: Vec<Ipv4Addr> = Vec::new();
    let mut looked: Option<Instant> = None;
    let mut packet = vec![0; 8 << 10];
    while !over.load(Ordering::Relaxed) {
        if looked.is_none_or(|at| at.elapsed() >= NETWORKS) {
            // The computer may get its address long after the plug-in started, and another one later.
            let now = addresses();
            if now != joined {
                for ip in joined.iter().filter(|ip| !now.contains(ip)) {
                    let _ = socket.leave_multicast_v4(&GROUP, ip);
                }
                for ip in now.iter().filter(|ip| !joined.contains(ip)) {
                    let _ = socket.join_multicast_v4(&GROUP, ip);
                }
                joined = now;
                announce(hub, socket, over);
            }
            looked = Some(Instant::now());
        }
        let began = Instant::now();
        match socket.recv_from(&mut packet) {
            Ok((length, from)) => {
                if let Ok(info) = serde_json::from_slice::<Info>(&packet[..length]) {
                    heard(hub, from, &info);
                }
            }
            // Mostly that nothing came. An error that comes at once must not make this a loop without a rest.
            Err(_) if began.elapsed() < TURN / 2 => std::thread::sleep(Duration::from_millis(200)),
            Err(_) => {}
        }
    }
}

/// A device said that it is there. It is asked who it is, which is also how it hears of this one.
fn heard(hub: &Arc<Hub>, from: SocketAddr, info: &Info) {
    let own = hub
        .info()
        .is_none_or(|own| own.fingerprint.eq_ignore_ascii_case(&info.fingerprint));
    if !own && info.port != 0 {
        let secure = info.protocol != "http";
        hub.probe(Address {
            ip: from.ip(),
            port: info.port,
            secure,
        });
    }
}

/// Asks every address of the networks this computer is in, each taken for one of 254, until `over`.
pub fn scan(hub: &Arc<Hub>, over: &(dyn Fn() -> bool + Sync)) {
    let own = addresses();
    let near = |ip: &Ipv4Addr| {
        let [a, b, c, _] = ip.octets();
        (1..255).map(move |d| Ipv4Addr::new(a, b, c, d))
    };
    let mut all: Vec<Ipv4Addr> = own.iter().flat_map(near).collect();
    all.sort();
    all.dedup();
    all.retain(|ip| !own.contains(ip));
    let next = AtomicU32::new(0);
    let ask = || {
        while let Some(ip) = all.get(next.fetch_add(1, Ordering::Relaxed) as usize) {
            let at = SocketAddr::from((*ip, PORT));
            if TcpStream::connect_timeout(&at, NEAR).is_ok() {
                hub.meet(at.ip(), at.port());
            }
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..AT_ONCE.min(all.len()) {
            scope.spawn(ask);
        }
        // More threads than these look at the time.
        scope.spawn(|| {
            while (next.load(Ordering::Relaxed) as usize) < all.len() {
                if over() {
                    next.store(all.len() as u32, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
    });
}

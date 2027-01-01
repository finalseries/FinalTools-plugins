//! Finding the Roon Servers of the local network: one question to a multicast group and to everyone, and an answer from
//! each server with the port it listens on. The port is another one from time to time, so it is asked for, not assumed.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

const PORT: u16 = 9003;
const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 90, 90);
/// What a Roon Server calls the service it answers for.
const SERVICE: &str = "00720724-5143-4a9b-abac-0e50cba674bb";
/// How long one socket is listened to before the next one's turn.
pub(crate) const TURN: Duration = Duration::from_millis(20);

/// A server that answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    /// The same for as long as the server is installed; what `info` calls `core_id`.
    pub id: String,
    pub name: String,
    pub at: SocketAddr,
}

/// `ask` is the question's number. A server passes over one it had a few seconds ago, so each question has its own.
fn question(ask: u128) -> Vec<u8> {
    let mut packet = b"SOOD\x02Q".to_vec();
    let hex = format!("{ask:032x}");
    let ask = [
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..],
    ]
    .join("-");
    for (name, value) in [("query_service_id", SERVICE), ("_tid", &ask)] {
        packet.push(name.len() as u8);
        packet.extend(name.bytes());
        packet.extend((value.len() as u16).to_be_bytes());
        packet.extend(value.bytes());
    }
    packet
}

/// The properties of an answer; none for a packet that is not one.
fn properties(packet: &[u8]) -> Option<BTreeMap<String, String>> {
    let mut rest = packet.strip_prefix(b"SOOD\x02R")?;
    let mut found = BTreeMap::new();
    while let Some((&length, after)) = rest.split_first() {
        let (name, after) = after.split_at_checked(length.into())?;
        let (length, after) = after.split_first_chunk::<2>()?;
        let name = std::str::from_utf8(name).ok().filter(|n| !n.is_empty())?;
        rest = after;
        // A property that is there without a value.
        if *length == [0xff; 2] {
            continue;
        }
        let (value, after) = after.split_at_checked(u16::from_be_bytes(*length).into())?;
        found.insert(name.into(), std::str::from_utf8(value).ok()?.into());
        rest = after;
    }
    Some(found)
}

fn server(packet: &[u8], from: IpAddr) -> Option<Server> {
    let mut found = properties(packet)?;
    if found.get("service_id")? != SERVICE {
        return None;
    }
    let port = found.get("http_port")?.parse().ok().filter(|p| *p != 0)?;
    let id = found.remove("unique_id").filter(|id| !id.is_empty())?;
    Some(Server {
        name: found.remove("name").unwrap_or_default(),
        id,
        at: (from, port).into(),
    })
}

/// A socket on each of the computer's addresses: with a VPN or a virtual machine's network beside the real one, Windows
/// would send from one of them only, and not always from the right one.
pub(crate) fn sockets() -> Vec<UdpSocket> {
    let name = std::env::var("COMPUTERNAME").unwrap_or_default();
    let of_name = (name.as_str(), 0).to_socket_addrs();
    let mut at: Vec<SocketAddr> = of_name.into_iter().flatten().collect();
    at.retain(SocketAddr::is_ipv4);
    at.push((Ipv4Addr::UNSPECIFIED, 0).into());
    let open = |at| {
        let socket = UdpSocket::bind(at)?;
        socket.set_broadcast(true)?;
        socket.set_multicast_ttl_v4(1)?;
        socket.set_read_timeout(Some(TURN))?;
        std::io::Result::Ok(socket)
    };
    at.into_iter().filter_map(|at| open(at).ok()).collect()
}

/// Asks once and hands each server that answers to `found`, until it says that this is enough or `wait` is over.
pub fn look(wait: Duration, mut found: impl FnMut(Server) -> bool) {
    let sockets = sockets();
    let by = Instant::now() + wait;
    for socket in &sockets {
        for to in [GROUP, Ipv4Addr::BROADCAST] {
            let _ = socket.send_to(&question(crate::random()), (to, PORT));
        }
    }
    let mut packet = [0; 4096];
    while Instant::now() < by {
        if sockets.is_empty() {
            return std::thread::sleep(wait);
        }
        for socket in &sockets {
            // An error is mostly that nothing came. A socket whose network went away fails at once, which must not
            // turn this into a loop without a rest.
            let began = Instant::now();
            match socket.recv_from(&mut packet) {
                Ok((length, from)) => {
                    let server = server(&packet[..length], from.ip());
                    if server.is_some_and(&mut found) {
                        return;
                    }
                }
                Err(_) => std::thread::sleep(TURN.saturating_sub(began.elapsed())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(properties: &[(&str, Option<&str>)]) -> Vec<u8> {
        let mut packet = b"SOOD\x02R".to_vec();
        for (name, value) in properties {
            packet.push(name.len() as u8);
            packet.extend(name.bytes());
            packet.extend(value.map_or([0xff; 2], |v| (v.len() as u16).to_be_bytes()));
            packet.extend(value.unwrap_or_default().bytes());
        }
        packet
    }

    const FROM: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7));

    #[test]
    fn a_question_names_the_service_and_its_own_number() {
        let packet = question(0x0123_4567_89ab_cdef_0011_2233_4455_6677);
        assert_eq!(&packet[..23], b"SOOD\x02Q\x10query_service_id");
        assert_eq!(packet[23..25], [0, 36]);
        assert_eq!(packet[25..61], *b"00720724-5143-4a9b-abac-0e50cba674bb");
        let number = b"\x04_tid\x00\x2401234567-89ab-cdef-0011-223344556677";
        assert_eq!(packet[61..], *number);
    }

    #[test]
    fn an_answer_gives_the_server() {
        let all = [
            ("name", Some("家")),
            ("tcp_port", None),
            ("display_version", Some("")),
            ("unique_id", Some("abc")),
            ("service_id", Some(SERVICE)),
            ("http_port", Some("9331")),
        ];
        let expected = Server {
            id: "abc".into(),
            name: "家".into(),
            at: (FROM, 9331).into(),
        };
        assert_eq!(server(&answer(&all), FROM), Some(expected));
        // Cut anywhere it is no answer, or one that lacks the port at its end.
        let whole = answer(&all);
        for length in 0..whole.len() {
            assert_eq!(server(&whole[..length], FROM), None, "{length}");
        }
    }

    #[test]
    fn what_is_not_a_servers_answer_is_passed_over() {
        let with = |service, port| {
            let id = ("unique_id", Some("abc"));
            answer(&[id, ("service_id", Some(service)), ("http_port", Some(port))])
        };
        assert!(server(&with(SERVICE, "9330"), FROM).is_some());
        assert_eq!(server(&with("another", "9330"), FROM), None);
        for port in ["0", "", "x", "70000"] {
            assert_eq!(server(&with(SERVICE, port), FROM), None);
        }
        assert_eq!(server(&question(1), FROM), None);
        assert_eq!(server(b"SOOD\x02R\x00\x00\x00", FROM), None);
    }
}

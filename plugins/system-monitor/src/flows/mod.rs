//! How much each connection receives and sends. Windows says it to an administrator alone, as it happens: [`trace`] hears
//! that, [`Event`] is one of it, and [`Tally`] adds up. Only how long something is and between which two ends is looked at;
//! what is in it Windows does not say (SPEC-ADAPTATIONS.md C20).

pub mod client;
pub mod groups;
pub mod service;
pub mod speed;
#[allow(unsafe_code)]
pub mod trace;
pub mod wire;

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::links::{End, Key};

/// What is asked for, by Windows' numbers: received and sent, of TCP and UDP, for IPv4 and IPv6. 18 and 34 are not: they
/// say of what was received once more that it was handed on.
pub const ASKED: [u16; 8] = [10, 11, 26, 27, 42, 43, 58, 59];

/// Whoever reads from it is told once a second what came, and as long as nobody does nothing is heard (C20).
pub const PIPE: &str = r"\\.\pipe\FinalTools.SystemMonitor.Flows";
/// What the trace is called that Windows keeps, also after its process was ended.
pub const SESSION: &str = "FinalTools.SystemMonitor.Flows";

/// So many flows are told apart between two looks. What more there are is counted by its process only.
const MOST: usize = 8192;

/// Of one process between two ends.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Flow {
    pub is_udp: bool,
    pub owner: u32,
    /// Of what is received by UDP it is where it was sent to, which many may share.
    pub local: End,
    pub remote: End,
}

impl Flow {
    /// Whether it stays in this computer, where whatever one receives another has sent.
    fn stays(&self) -> bool {
        let here = self.local.address.to_canonical();
        let there = self.remote.address.to_canonical();
        here == there || here.is_loopback() || there.is_loopback()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sums {
    pub received: u64,
    pub sent: u64,
}

impl Sums {
    pub fn add(&mut self, more: Sums) {
        self.received = self.received.saturating_add(more.received);
        self.sent = self.sent.saturating_add(more.sent);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub flow: Flow,
    pub sums: Sums,
}

fn at<const N: usize>(of: &[u8], from: usize) -> Option<[u8; N]> {
    of.get(from..from.checked_add(N)?)?.try_into().ok()
}

impl Event {
    /// The process, how long, the two addresses, and the two ports as they are sent. None of any other form.
    pub fn read(id: u16, of: &[u8]) -> Option<Event> {
        let (is_udp, is_received, is_four) = match id {
            10 => (false, false, true),
            11 => (false, true, true),
            26 => (false, false, false),
            27 => (false, true, false),
            42 => (true, false, true),
            43 => (true, true, true),
            58 => (true, false, false),
            59 => (true, true, false),
            _ => return None,
        };
        let owner = u32::from_le_bytes(at(of, 0)?);
        let long = u64::from(u32::from_le_bytes(at(of, 4)?));
        let (one, other, ports): (IpAddr, IpAddr, usize) = match is_four {
            true => (
                Ipv4Addr::from(at::<4>(of, 8)?).into(),
                Ipv4Addr::from(at::<4>(of, 12)?).into(),
                16,
            ),
            false => (
                Ipv6Addr::from(at::<16>(of, 8)?).into(),
                Ipv6Addr::from(at::<16>(of, 24)?).into(),
                40,
            ),
        };
        let end = |address, from| {
            Some(End {
                address,
                zone: 0,
                port: u16::from_be_bytes(at(of, from)?),
            })
        };
        let (first, second) = (end(one, ports)?, end(other, ports + 2)?);
        // Of TCP the other end is always the first. Of UDP it is where the data goes.
        let (local, remote) = match is_udp && is_received {
            true => (first, second),
            false => (second, first),
        };
        let sums = match is_received {
            true => Sums {
                received: long,
                sent: 0,
            },
            false => Sums {
                received: 0,
                sent: long,
            },
        };
        let flow = Flow {
            is_udp,
            owner,
            local,
            remote,
        };
        Some(Event { flow, sums })
    }
}

/// What came since it was looked at last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub flows: HashMap<Flow, Sums>,
    /// Of each process, with what had no room in `flows`.
    pub owners: HashMap<u32, Sums>,
    /// Of all together, but only what came into the computer or left it.
    pub outside: Sums,
}

impl Tally {
    pub fn add(&mut self, event: Event) {
        self.owners
            .entry(event.flow.owner)
            .or_default()
            .add(event.sums);
        if !event.flow.stays() {
            self.outside.add(event.sums);
        }
        self.add_flow(event.flow, event.sums);
    }

    fn add_flow(&mut self, flow: Flow, sums: Sums) {
        if let Some(own) = self.flows.get_mut(&flow) {
            own.add(sums);
        } else if self.flows.len() < MOST {
            self.flows.insert(flow, sums);
        }
    }

    /// With what came at another time.
    pub fn join(&mut self, other: &Tally) {
        for (flow, sums) in &other.flows {
            self.add_flow(flow.clone(), *sums);
        }
        for (owner, sums) in &other.owners {
            self.owners.entry(*owner).or_default().add(*sums);
        }
        self.outside.add(other.outside);
    }

    pub fn by_row(&self) -> Rows<'_> {
        let mut ports: HashMap<Port, Sums> = HashMap::new();
        let mut others: HashMap<Port, HashMap<&End, Sums>> = HashMap::new();
        for (flow, sums) in self.flows.iter().filter(|(flow, _)| flow.is_udp) {
            let port = Port::of(flow.owner, &flow.local);
            ports.entry(port).or_default().add(*sums);
            let others = others.entry(port).or_default();
            // One may be reached at several addresses of this computer, which the table does not say.
            others.entry(&flow.remote).or_default().add(*sums);
        }
        Rows {
            flows: &self.flows,
            ports,
            others,
        }
    }
}

/// Of a process, for UDP.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Port {
    owner: u32,
    is_four: bool,
    port: u16,
}

impl Port {
    pub fn of(owner: u32, end: &End) -> Port {
        Port {
            owner,
            is_four: end.address.is_ipv4(),
            port: end.port,
        }
    }
}

/// The same for the rows of the page.
pub struct Rows<'a> {
    flows: &'a HashMap<Flow, Sums>,
    ports: HashMap<Port, Sums>,
    others: HashMap<Port, HashMap<&'a End, Sums>>,
}

impl Rows<'_> {
    /// With whom there was something at a port of UDP, of which Windows' table says nothing.
    pub fn others(&self, port: &Port) -> impl Iterator<Item = (&&End, &Sums)> {
        self.others.get(port).into_iter().flatten()
    }

    /// Windows has no other end for UDP there, and often no one address either, so that is known by its process and its
    /// port, whoever is at the other end.
    pub fn of(&self, key: &Key) -> Sums {
        // Which of its networks an address is of is not said with an event.
        let bare = |end: &End| End {
            zone: 0,
            ..end.clone()
        };
        let sums = match (key.is_udp, &key.remote) {
            (true, _) => self.ports.get(&Port::of(key.owner, &key.local)),
            (false, Some(remote)) => self.flows.get(&Flow {
                is_udp: false,
                owner: key.owner,
                local: bare(&key.local),
                remote: bare(remote),
            }),
            (false, None) => None,
        };
        sums.copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::tests::{end, key};

    /// As Windows writes one.
    fn written(owner: u32, long: u32, first: &End, second: &End) -> Vec<u8> {
        let mut all = [owner.to_le_bytes(), long.to_le_bytes()].concat();
        for address in [first.address, second.address] {
            match address {
                IpAddr::V4(a) => all.extend(a.octets()),
                IpAddr::V6(a) => all.extend(a.octets()),
            }
        }
        all.extend(first.port.to_be_bytes());
        all.extend(second.port.to_be_bytes());
        // More follows, of which nothing is needed.
        all.extend([0; 8]);
        all
    }

    #[test]
    fn which_end_is_this_computer() {
        for (four, here, there) in [
            (true, end("192.0.2.1", 50_000), end("198.51.100.7", 443)),
            (false, end("2001:db8::1", 50_000), end("2001:db8::7", 443)),
        ] {
            let by = if four { 0 } else { 16 };
            for (id, is_udp, is_received) in [
                (10, false, false),
                (11, false, true),
                (42, true, false),
                (43, true, true),
            ] {
                let of = match is_udp && is_received {
                    true => written(7, 1400, &here, &there),
                    false => written(7, 1400, &there, &here),
                };
                let event = Event::read(id + by, &of).unwrap();
                assert_eq!(event.flow.local, here, "{id}");
                assert_eq!(event.flow.remote, there, "{id}");
                assert_eq!((event.flow.owner, event.flow.is_udp), (7, is_udp));
                let sums = (event.sums.received, event.sums.sent);
                assert_eq!(sums, if is_received { (1400, 0) } else { (0, 1400) });
            }
        }
    }

    #[test]
    fn what_is_cut_short_or_something_else_is_nothing() {
        let whole = written(7, 1400, &end("192.0.2.1", 1), &end("192.0.2.2", 2));
        for long in 0..20 {
            assert_eq!(Event::read(11, &whole[..long]), None, "{long}");
        }
        assert!(Event::read(11, &whole[..20]).is_some());
        // The same once more, which would make it twice as much.
        assert_eq!(Event::read(18, &whole), None);
        assert_eq!(Event::read(12, &whole), None);
        assert_eq!(Event::read(27, &whole), None, "too short for IPv6");
    }

    #[test]
    fn each_connection_has_its_own() {
        let (one, two) = (end("192.0.2.1", 50_000), end("192.0.2.1", 50_001));
        let there = end("198.51.100.7", 443);
        let mut tally = Tally::default();
        for (from, long, times) in [(&one, 1000, 3), (&two, 10, 2)] {
            for _ in 0..times {
                tally.add(Event::read(11, &written(7, long, &there, from)).unwrap());
            }
        }
        tally.add(Event::read(10, &written(7, 5, &there, &one)).unwrap());
        let of = |local: &End, owner| {
            tally
                .by_row()
                .of(&key(false, owner, local.clone(), Some(there.clone())))
        };
        assert_eq!((of(&one, 7).received, of(&one, 7).sent), (3000, 5));
        assert_eq!(of(&two, 7).received, 20);
        assert_eq!(of(&one, 8), Sums::default(), "of another process");
        let listens = key(false, 7, one.clone(), None);
        assert_eq!(tally.by_row().of(&listens), Sums::default());
        assert_eq!(tally.owners[&7].received, 3020);
    }

    #[test]
    fn udp_is_known_by_its_port() {
        let mut tally = Tally::default();
        // To everybody near, which is no address of this computer; and to this one.
        for to in [end("ff02::fb", 5353), end("2001:db8::1", 5353)] {
            let from = end("fe80::7", 5353);
            tally.add(Event::read(59, &written(7, 100, &to, &from)).unwrap());
        }
        let row = key(true, 7, end("::", 5353), None);
        assert_eq!(tally.by_row().of(&row).received, 200);
        let four = key(true, 7, end("0.0.0.0", 5353), None);
        assert_eq!(tally.by_row().of(&four), Sums::default());
    }

    #[test]
    fn too_many_are_still_counted_by_their_process() {
        let mut tally = Tally::default();
        let here = end("192.0.2.1", 1);
        for n in 0..MOST as u32 + 50 {
            let there = End {
                address: Ipv4Addr::from(0x0a00_0000 + n).into(),
                zone: 0,
                port: 1,
            };
            tally.add(Event::read(42, &written(7, 2, &there, &here)).unwrap());
        }
        assert_eq!(tally.flows.len(), MOST);
        assert_eq!(tally.owners[&7].sent, 2 * (MOST as u64 + 50));
    }
}

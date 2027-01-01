//! How the service tells the window what came, over the pipe that goes one way. First there are as many bytes as of anything
//! else it says, by which it is known what follows; then, if it could be heard at all, how many there are of each, and these.

use std::io::{self, Read};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use super::{at, Flow, Sums, Tally, MOST};
use crate::links::End;
use crate::source::Lack;

/// What is in front of everything the service says.
pub const HEAD: usize = 8;
/// Its fifth byte, where the temperature has 0 to 3.
pub const KIND: u8 = 4;
pub(crate) const MARK: [u8; 4] = *b"FTR1";

const FRONT: usize = 40;
const FLOW: usize = 60;
const OWNER: usize = 20;
/// There are not so many processes. More are not believed.
const MOST_OWNERS: usize = 1 << 16;

const LACKS: [(Lack, u8); 5] = [
    (Lack::Administrator, 1),
    (Lack::Denied, 2),
    (Lack::NoAnswer, 3),
    (Lack::NotProvided, 4),
    (Lack::Unknown, 5),
];

/// Never 0, which stands for that nothing is lacking.
pub(crate) fn number(of: Lack) -> u8 {
    LACKS.iter().find(|(l, _)| *l == of).map_or(5, |(_, n)| *n)
}

pub(crate) fn lack(number: u8) -> Option<Lack> {
    let of = LACKS.iter().find(|(_, n)| *n == number);
    of.map(|(lack, _)| *lack)
}

/// What came within a time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    pub tally: Tally,
    pub over: Duration,
    /// When it ended, as [`crate::heat::sys::ticks`] says: what waited in the pipe for long is not of now.
    pub at: u64,
    /// Something had no room in it, so that the sums are too low.
    pub is_short: bool,
}

pub fn written(heard: &Result<Heard, Lack>) -> Vec<u8> {
    let why = match heard {
        Ok(_) => 0,
        Err(lack) => number(*lack),
    };
    let mut all = [&MARK[..], &[KIND, why, 0, 0]].concat();
    let Ok(heard) = heard else { return all };
    let tally = &heard.tally;
    let owners = tally.owners.len().min(MOST_OWNERS);
    all.reserve(FRONT + tally.flows.len() * FLOW + owners * OWNER);
    let over = u32::try_from(heard.over.as_millis()).unwrap_or(u32::MAX);
    for number in [
        over,
        u32::from(heard.is_short || tally.is_full),
        tally.flows.len() as u32,
        owners as u32,
    ] {
        all.extend(number.to_le_bytes());
    }
    write_sums(&mut all, &tally.outside);
    all.extend(heard.at.to_le_bytes());
    for (flow, sums) in &tally.flows {
        let is_four = flow.local.address.is_ipv4();
        all.extend([u8::from(flow.is_udp), u8::from(is_four), 0, 0]);
        all.extend(flow.owner.to_le_bytes());
        for end in [&flow.local, &flow.remote] {
            match end.address {
                IpAddr::V4(a) => all.extend([a.octets().as_slice(), &[0; 12]].concat()),
                IpAddr::V6(a) => all.extend(a.octets()),
            }
            all.extend(end.port.to_le_bytes());
        }
        write_sums(&mut all, sums);
    }
    for (owner, sums) in tally.owners.iter().take(owners) {
        all.extend(owner.to_le_bytes());
        write_sums(&mut all, sums);
    }
    all
}

fn write_sums(to: &mut Vec<u8>, sums: &Sums) {
    to.extend(sums.received.to_le_bytes());
    to.extend(sums.sent.to_le_bytes());
}

/// After what is in front of it was read. An error also for what is not in this form: where the next would begin is not
/// known then.
pub fn read(head: [u8; HEAD], from: &mut impl Read) -> io::Result<Result<Heard, Lack>> {
    let odd = || io::Error::from(io::ErrorKind::InvalidData);
    let [a, b, c, d, kind, why, ..] = head;
    if [a, b, c, d] != MARK || kind != KIND {
        return Err(odd());
    }
    if why != 0 {
        return lack(why).map(Err).ok_or_else(odd);
    }
    let mut front = [0; FRONT];
    from.read_exact(&mut front)?;
    let word = |from| at(&front, from).map(u32::from_le_bytes).ok_or_else(odd);
    let (over, is_short) = (word(0)?, word(4)? != 0);
    let (flows, owners) = (word(8)? as usize, word(12)? as usize);
    if flows > MOST || owners > MOST_OWNERS {
        return Err(odd());
    }
    let mut tally = Tally {
        outside: sums(&front, 16).ok_or_else(odd)?,
        ..Tally::default()
    };
    let mut of = vec![0; flows * FLOW + owners * OWNER];
    from.read_exact(&mut of)?;
    let (each, rest) = of.split_at(flows * FLOW);
    for of in each.as_chunks::<FLOW>().0 {
        let (flow, sums) = flow(of).ok_or_else(odd)?;
        tally.flows.insert(flow, sums);
    }
    for of in rest.as_chunks::<OWNER>().0 {
        let owner = at(of, 0).map(u32::from_le_bytes).ok_or_else(odd)?;
        tally.owners.insert(owner, sums(of, 4).ok_or_else(odd)?);
    }
    Ok(Ok(Heard {
        tally,
        over: Duration::from_millis(over.into()),
        at: at(&front, 32).map(u64::from_le_bytes).ok_or_else(odd)?,
        is_short,
    }))
}

fn sums(of: &[u8], from: usize) -> Option<Sums> {
    Some(Sums {
        received: u64::from_le_bytes(at(of, from)?),
        sent: u64::from_le_bytes(at(of, from + 8)?),
    })
}

fn flow(of: &[u8]) -> Option<(Flow, Sums)> {
    let [is_udp, is_four, ..] = at::<4>(of, 0)?;
    let end = |from| {
        let address = match is_four {
            0 => Ipv6Addr::from(at::<16>(of, from)?).into(),
            _ => Ipv4Addr::from(at::<4>(of, from)?).into(),
        };
        Some(End {
            address,
            zone: 0,
            port: u16::from_le_bytes(at(of, from + 16)?),
        })
    };
    let flow = Flow {
        is_udp: is_udp != 0,
        owner: u32::from_le_bytes(at(of, 4)?),
        local: end(8)?,
        remote: end(26)?,
    };
    Some((flow, sums(of, 44)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::tests::end;

    fn some() -> Heard {
        let mut tally = Tally::default();
        for (n, (is_udp, local, remote)) in [
            (false, end("192.0.2.1", 50_000), end("198.51.100.7", 443)),
            (true, end("2001:db8::1", 5353), end("2001:db8::7", 65_535)),
            // One of IPv4 in one of IPv6 stays what it is.
            (
                false,
                end("::ffff:192.0.2.1", 1),
                end("::ffff:192.0.2.2", 2),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let sums = Sums {
                received: u64::MAX - n as u64,
                sent: 7 * n as u64,
            };
            let owner = 4 + n as u32;
            let flow = Flow {
                is_udp,
                owner,
                local,
                remote,
            };
            tally.flows.insert(flow, sums);
            tally.owners.insert(owner, sums);
        }
        tally.outside = Sums {
            received: 12,
            sent: 34,
        };
        Heard {
            tally,
            over: Duration::from_millis(1003),
            at: 987_654_321,
            is_short: true,
        }
    }

    fn back(all: &[u8]) -> io::Result<Result<Heard, Lack>> {
        let (head, mut rest) = all.split_first_chunk().unwrap();
        let heard = read(*head, &mut rest)?;
        assert!(rest.is_empty(), "{} left", rest.len());
        Ok(heard)
    }

    #[test]
    fn what_is_told_is_what_was_heard() {
        for heard in [Ok(some()), Ok(Heard::default())] {
            assert_eq!(back(&written(&heard)).unwrap(), heard);
        }
        for (lack, _) in LACKS {
            assert_eq!(back(&written(&Err(lack))).unwrap(), Err(lack));
        }
        let other = written(&Err(Lack::Asleep));
        assert_eq!(back(&other).unwrap(), Err(Lack::Unknown));
    }

    #[test]
    fn what_is_in_another_form_is_not_believed() {
        let whole = written(&Ok(some()));
        for long in HEAD..whole.len() {
            assert!(back(&whole[..long]).is_err(), "{long}");
        }
        for (at, with) in [(0, b'X'), (4, 0), (5, 99), (18, 0xff), (22, 0xff)] {
            let mut odd = whole.clone();
            odd[at] = with;
            assert!(back(&odd).is_err(), "{at}");
        }
    }
}

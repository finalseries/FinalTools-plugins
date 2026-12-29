//! Finding the TVs of the local network that take Google Cast: one question by multicast DNS, and an answer from each with its
//! name and address. The question comes from a port of its own, so that the answers come to it alone: nothing here listens for
//! others, and Windows asks nobody about it.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use crate::sood::{sockets, TURN};
use crate::zones::clean;

const TO: (Ipv4Addr, u16) = (Ipv4Addr::new(224, 0, 0, 251), 5353);
const SERVICE: &str = "_googlecast._tcp.local";
/// Asked again meanwhile: one that sleeps wakes up at the first question.
const AGAIN: Duration = Duration::from_millis(700);
const POINTER: u16 = 12;
const TEXT: u16 = 16;
const PLACE: u16 = 33;
/// Can show a picture. A speaker cannot.
const SHOWS: u32 = 1;

/// One that answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tv {
    /// The same for as long as it is not reset.
    pub id: String,
    pub name: String,
    pub at: SocketAddr,
}

fn question() -> Vec<u8> {
    let mut packet = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for part in SERVICE.split('.') {
        packet.push(part.len() as u8);
        packet.extend(part.bytes());
    }
    packet.push(0);
    packet.extend(POINTER.to_be_bytes());
    // Of the internet, and the answer to nobody else.
    packet.extend(0x8001u16.to_be_bytes());
    packet
}

/// A name that begins at `from`, and where what follows it begins. A part of it may be written elsewhere in the packet.
fn name(packet: &[u8], from: usize) -> Option<(String, usize)> {
    let (mut at, mut after) = (from, None);
    let mut parts = Vec::new();
    // One that refers to itself is none.
    for _ in 0..64 {
        let length = *packet.get(at)?;
        match length {
            0 => return Some((parts.join("."), after.unwrap_or(at + 1))),
            1..64 => {
                let part = packet.get(at + 1..)?.get(..length.into())?;
                parts.push(String::from_utf8_lossy(part).into_owned());
                at += 1 + usize::from(length);
            }
            192.. => {
                after.get_or_insert(at + 2);
                at = usize::from(length & 63) << 8 | usize::from(*packet.get(at + 1)?);
            }
            _ => return None,
        }
    }
    None
}

/// The TV that sent this, if it is one.
fn tv(packet: &[u8], from: IpAddr) -> Option<Tv> {
    let number = |at: usize| {
        let two = packet.get(at..at + 2)?;
        Some(u16::from_be_bytes([two[0], two[1]]))
    };
    if number(2)? & 0x8000 == 0 {
        return None;
    }
    let mut at = 12;
    for _ in 0..number(4)? {
        at = name(packet, at)?.1 + 4;
    }
    let all = [6, 8, 10].iter().map(|n| number(*n).map(usize::from));
    let (mut own, mut port, mut texts) = (false, None, Vec::new());
    for _ in 0..all.sum::<Option<usize>>()? {
        let (of, next) = name(packet, at)?;
        let ends = next + 10 + usize::from(number(next + 8)?);
        let data = packet.get(next + 10..ends)?;
        let of = of.to_ascii_lowercase();
        if of.ends_with(SERVICE) {
            match number(next)? {
                POINTER => own = true,
                PLACE => port = number(next + 14).filter(|p| *p != 0),
                TEXT => texts = data.to_vec(),
                _ => {}
            }
        }
        at = ends;
    }
    let mut rest = &texts[..];
    let (mut id, mut called, mut model, mut can) = (None, None, None, None);
    while let Some((&length, after)) = rest.split_first() {
        let (text, after) = after.split_at_checked(length.into())?;
        rest = after;
        let text = String::from_utf8_lossy(text);
        let Some((key, value)) = text.split_once('=') else {
            continue;
        };
        match key {
            "id" => id = Some(value.to_owned()),
            "fn" => called = Some(clean(value)),
            "md" => model = Some(clean(value)),
            "ca" => can = value.parse::<u32>().ok(),
            _ => {}
        }
    }
    let shows = can.is_none_or(|can| can & SHOWS != 0);
    let named = called.into_iter().chain(model).find(|n| !n.is_empty());
    (own && shows).then_some(())?;
    Some(Tv {
        id: id.filter(|id| !id.is_empty())?,
        name: named.unwrap_or("电视".into()),
        at: (from, port?).into(),
    })
}

/// Asks, and hands each TV that answers to `found`, until it says that this is enough or `wait` is over.
pub fn look(wait: Duration, mut found: impl FnMut(Tv) -> bool) {
    let sockets = sockets();
    let (begun, question) = (Instant::now(), question());
    let mut asked = 0;
    let mut packet = [0; 4096];
    while begun.elapsed() < wait {
        if begun.elapsed() >= AGAIN * asked {
            asked += 1;
            for socket in &sockets {
                let _ = socket.send_to(&question, TO);
            }
        }
        if sockets.is_empty() {
            std::thread::sleep(TURN);
        }
        for socket in &sockets {
            // See [`crate::sood::look`].
            let began = Instant::now();
            match socket.recv_from(&mut packet) {
                Ok((length, from)) => {
                    if tv(&packet[..length], from.ip()).is_some_and(&mut found) {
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

    const FROM: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 7));

    /// An answer as a TV sends it: the names after the first refer to that.
    fn answer(texts: &[&str], port: u16) -> Vec<u8> {
        let mut packet = question();
        (packet[2], packet[3]) = (0x84, 0);
        // No question, one answer, two that belong to it.
        packet[5] = 0;
        (packet[7], packet[11]) = (1, 2);
        packet.truncate(packet.len() - 4);
        let own = packet.len() + 10;
        let mut more = |name: &[u8], kind: u16, data: &[u8]| {
            packet.extend(name);
            packet.extend(kind.to_be_bytes());
            packet.extend([0, 1, 0, 0, 0, 120]);
            packet.extend((data.len() as u16).to_be_bytes());
            packet.extend(data);
        };
        more(&[], POINTER, b"\x06the-tv\xc0\x0c");
        let own = [0xc0, own as u8];
        let texts: Vec<u8> = texts
            .iter()
            .flat_map(|t| [&[t.len() as u8], t.as_bytes()].concat())
            .collect();
        more(&own, TEXT, &texts);
        let port = port.to_be_bytes();
        more(&own, PLACE, &[&[0, 0, 0, 0], &port[..], &own[..]].concat());
        packet
    }

    #[test]
    fn a_tv_is_known_by_what_it_answers() {
        let all = ["id=abc", "md=MiTV", "fn=客厅\n电视", "ca=264197"];
        let one = Tv {
            id: "abc".into(),
            name: "客厅 电视".into(),
            at: (FROM, 8009).into(),
        };
        assert_eq!(tv(&answer(&all, 8009), FROM), Some(one.clone()));
        let unnamed = tv(&answer(&["id=abc", "md=MiTV", "fn="], 8009), FROM);
        assert_eq!(unnamed.unwrap().name, "MiTV");
        // A speaker, one that says nothing of itself, and the question itself.
        assert_eq!(tv(&answer(&["id=abc", "ca=4"], 8009), FROM), None);
        assert_eq!(tv(&answer(&[], 8009), FROM), None);
        assert_eq!(tv(&answer(&all, 0), FROM), None);
        assert_eq!(tv(&question(), FROM), None);
    }

    #[test]
    fn what_is_no_answer_is_none_wherever_it_ends() {
        let whole = answer(&["id=abc", "fn=TV"], 8009);
        for length in 0..whole.len() {
            assert_eq!(tv(&whole[..length], FROM), None, "{length}");
        }
        for at in 0..whole.len() {
            for with in [0, 0x3f, 0x80, 0xc0, 0xff] {
                let mut wrong = whole.clone();
                wrong[at] = with;
                let _ = tv(&wrong, FROM);
            }
        }
        // A name that refers to itself.
        let mut turns = whole;
        (turns[12], turns[13]) = (0xc0, 12);
        assert_eq!(tv(&turns, FROM), None);
    }

    #[test]
    #[ignore = "asks the local network"]
    fn the_tvs_here() {
        look(Duration::from_secs(3), |tv| {
            println!("{tv:?}");
            false
        });
    }
}

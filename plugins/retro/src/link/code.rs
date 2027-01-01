//! What two people send each other through some other program: the invitation, and the answer to it when a router wants one.
//! Both are one word that can be copied with other words around it.

use std::net::{Ipv4Addr, SocketAddrV4};

use sha2::{Digest, Sha256};

/// What both begin with.
const BEGINS: &str = "gbalink-";
const LETTERS: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
/// Of how these words are made. Another one is not understood.
const KIND: u8 = 1;
/// How many places a computer may be reached at.
pub const PLACES: usize = 6;

pub type Secret = [u8; 16];

/// What a room is told apart by, without giving its secret away.
pub type Tag = [u8; 4];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Code {
    /// From whoever has the room. Nobody without the secret can take part or read along.
    Invitation {
        secret: Secret,
        places: Vec<SocketAddrV4>,
    },
    /// Where whoever was invited is to be reached.
    Answer {
        room: Tag,
        places: Vec<SocketAddrV4>,
    },
}

pub fn tag(secret: &Secret) -> Tag {
    let all = Sha256::new().chain_update(b"room").chain_update(secret);
    let all = all.finalize();
    [all[0], all[1], all[2], all[3]]
}

impl Code {
    pub fn write(&self) -> String {
        let (which, first, places): (u8, &[u8], _) = match self {
            Code::Invitation { secret, places } => (0, secret, places),
            Code::Answer { room, places } => (1, room, places),
        };
        let mut all = vec![KIND << 4 | which];
        all.extend(first);
        for place in places.iter().take(PLACES) {
            all.extend(place.ip().octets());
            all.extend(place.port().to_be_bytes());
        }
        let check = Sha256::digest(&all);
        all.extend(&check[..2]);

        let mut words = BEGINS.to_string();
        let (mut held, mut bits) = (0_u32, 0);
        for byte in all {
            held = held << 8 | u32::from(byte);
            bits += 8;
            while bits >= 5 {
                bits -= 5;
                words.push(LETTERS[(held >> bits) as usize & 31] as char);
            }
        }
        if bits > 0 {
            words.push(LETTERS[(held << (5 - bits)) as usize & 31] as char);
        }
        words
    }

    /// The first that is in `text`.
    pub fn find(text: &str) -> Option<Code> {
        let text = text.to_ascii_lowercase();
        text.match_indices(BEGINS)
            .find_map(|(at, _)| Code::read(&text[at + BEGINS.len()..]))
    }

    fn read(words: &str) -> Option<Code> {
        let mut all = Vec::new();
        let (mut held, mut bits) = (0_u32, 0);
        for letter in words.bytes() {
            let Some(value) = LETTERS.iter().position(|l| *l == letter) else {
                break;
            };
            held = held << 5 | value as u32;
            bits += 5;
            if bits >= 8 {
                bits -= 8;
                all.push((held >> bits) as u8);
            }
            if all.len() > 64 {
                return None;
            }
        }
        let (all, check) = all.split_last_chunk::<2>()?;
        if Sha256::digest(all)[..2] != *check {
            return None;
        }
        let (which, rest) = all.split_first()?;
        if which >> 4 != KIND {
            return None;
        }
        match which & 15 {
            0 => {
                let (secret, rest) = rest.split_first_chunk()?;
                let places = places(rest)?;
                Some(Code::Invitation {
                    secret: *secret,
                    places,
                })
            }
            1 => {
                let (room, rest) = rest.split_first_chunk()?;
                let places = places(rest)?;
                Some(Code::Answer {
                    room: *room,
                    places,
                })
            }
            _ => None,
        }
    }
}

/// Whether one computer alone can be there.
pub fn is_ones_own(place: &SocketAddrV4) -> bool {
    let ip = place.ip();
    !(ip.is_unspecified() || ip.is_multicast() || ip.is_broadcast() || place.port() == 0)
}

fn places(bytes: &[u8]) -> Option<Vec<SocketAddrV4>> {
    let (all, rest) = bytes.as_chunks::<6>();
    if !rest.is_empty() || all.is_empty() || all.len() > PLACES {
        return None;
    }
    let read = |b: &[u8; 6]| {
        let ip = Ipv4Addr::new(b[0], b[1], b[2], b[3]);
        let port = u16::from_be_bytes([b[4], b[5]]);
        let place = SocketAddrV4::new(ip, port);
        is_ones_own(&place).then_some(place)
    };
    all.iter().map(read).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> Vec<SocketAddrV4> {
        ["203.0.113.7:50123", "192.168.1.20:50123"]
            .map(|p| p.parse().unwrap())
            .into()
    }

    #[test]
    fn a_code_is_found_among_other_words() {
        let invitation = Code::Invitation {
            secret: [7; 16],
            places: places(),
        };
        let answer = Code::Answer {
            room: tag(&[7; 16]),
            places: places(),
        };
        for code in [invitation, answer] {
            let word = code.write();
            assert!(word.len() < 64, "{word}");
            for text in [
                word.clone(),
                format!("来玩：{word}，快点\r\n"),
                format!("gbalink- {}", word.to_uppercase()),
            ] {
                assert_eq!(Code::find(&text), Some(code.clone()), "{text}");
            }
        }
    }

    #[test]
    fn what_is_no_code_is_none() {
        let code = Code::Invitation {
            secret: [9; 16],
            places: places(),
        };
        let word = code.write();
        // Cut off, and with one letter that is another.
        assert_eq!(Code::find(&word[..word.len() - 4]), None);
        let at = word.len() / 2;
        let other = if word.as_bytes()[at] == b'a' {
            "b"
        } else {
            "a"
        };
        let changed = format!("{}{other}{}", &word[..at], &word[at + 1..]);
        assert_eq!(Code::find(&changed), None);
        for text in ["", "gbalink-", "gbalink-aaaa", "你好"] {
            assert_eq!(Code::find(text), None);
        }
        // To nobody, and to everybody.
        for place in [
            "0.0.0.0:5",
            "224.0.0.1:5",
            "255.255.255.255:5",
            "10.0.0.1:0",
        ] {
            let places = vec![place.parse().unwrap()];
            let secret = [1; 16];
            let word = Code::Invitation { secret, places }.write();
            assert_eq!(Code::find(&word), None, "{place}");
        }
    }
}

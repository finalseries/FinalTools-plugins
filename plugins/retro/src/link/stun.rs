//! Asks a server on the internet under which address it sees this computer: what the router made of it. That is all such a server
//! is told and tells (RFC 8489).

use std::net::{Ipv4Addr, SocketAddrV4};

use super::code::is_ones_own;

const COOKIE: u32 = 0x2112_a442;

pub type Id = [u8; 12];

pub fn ask(id: &Id) -> Vec<u8> {
    let mut all = vec![0, 1, 0, 0];
    all.extend(COOKIE.to_be_bytes());
    all.extend(id);
    all
}

/// The address in the answer to `id`. None when it is something else.
pub fn answer(bytes: &[u8], id: &Id) -> Option<SocketAddrV4> {
    let (head, mut rest) = bytes.split_first_chunk::<20>()?;
    if head[..2] != [1, 1] || head[4..8] != COOKIE.to_be_bytes() || head[8..] != *id {
        return None;
    }
    // All of it is there, and nothing else.
    let long = usize::from(u16::from_be_bytes([head[2], head[3]]));
    if long != rest.len() || !long.is_multiple_of(4) {
        return None;
    }
    let mut found = None;
    while let Some((about, more)) = rest.split_first_chunk::<4>() {
        let kind = u16::from_be_bytes([about[0], about[1]]);
        let long = usize::from(u16::from_be_bytes([about[2], about[3]]));
        let value = more.get(..long)?;
        // XOR-MAPPED-ADDRESS, of the fourth version.
        if let (0x20, [_, 1, p0, p1, a, b, c, d]) = (kind, value) {
            let port = u16::from_be_bytes([*p0, *p1]) ^ (COOKIE >> 16) as u16;
            let ip = u32::from_be_bytes([*a, *b, *c, *d]) ^ COOKIE;
            let place = SocketAddrV4::new(Ipv4Addr::from(ip), port);
            found = found.or(Some(place));
        }
        rest = more.get(long.next_multiple_of(4)..)?;
    }
    found.filter(is_ones_own)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// What a server says to who asked from `place`.
    pub fn says(asked: &[u8], place: SocketAddrV4) -> Vec<u8> {
        let mut all = vec![1, 1, 0, 20];
        all.extend(&asked[4..20]);
        // Something else before it, which is not as long as it is made.
        all.extend([0x80, 0x22, 0, 3, b'a', b'b', b'c', 0]);
        all.extend([0, 0x20, 0, 8, 0, 1]);
        all.extend((place.port() ^ 0x2112).to_be_bytes());
        all.extend((u32::from(*place.ip()) ^ COOKIE).to_be_bytes());
        all
    }

    #[test]
    fn the_address_is_read() {
        let place = "203.0.113.9:40000".parse().unwrap();
        let says = says(&ask(&[7; 12]), place);
        assert_eq!(answer(&says, &[7; 12]), Some(place));
        assert_eq!(answer(&says, &[8; 12]), None);
        for nobody in [
            "0.0.0.0:40000",
            "224.0.0.1:40000",
            "255.255.255.255:40000",
            "203.0.113.9:0",
        ] {
            let says = self::says(&ask(&[7; 12]), nobody.parse().unwrap());
            assert_eq!(answer(&says, &[7; 12]), None);
        }
        // One that says that there is nothing in it, and one with more behind it.
        let mut empty = says.clone();
        empty[3] = 0;
        assert_eq!(answer(&empty, &[7; 12]), None);
        // One with something after the address that is cut off.
        let mut broken = [&says[..], &[0x80, 0x22, 0, 9, 1, 2, 3, 4]].concat();
        broken[3] += 8;
        assert_eq!(answer(&broken, &[7; 12]), None);
        broken[says.len() + 3] = 3;
        assert_eq!(answer(&broken, &[7; 12]), Some(place));
        let longer = [&says[..], &[0; 4]].concat();
        assert_eq!(answer(&longer, &[7; 12]), None);
        for end in 0..says.len() {
            assert_eq!(answer(&says[..end], &[7; 12]), None);
        }
    }
}

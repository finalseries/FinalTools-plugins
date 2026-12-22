//! Base64 (RFC 4648, the standard alphabet), written here for want of a dependency that is already in the lockfile.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// What each byte stands for; 255 for one outside the alphabet.
const VALUES: [u8; 256] = {
    let mut values = [255u8; 256];
    let mut i = 0;
    while i < 64 {
        values[ALPHABET[i] as usize] = i as u8;
        i += 1;
    }
    values
};

pub fn encode_into(bytes: &[u8], out: &mut String) {
    let digit = |n: u32, shift: u32| ALPHABET[(n >> shift & 63) as usize] as char;
    for chunk in bytes.chunks(3) {
        let n = u32::from(chunk[0]) << 16
            | u32::from(chunk.get(1).copied().unwrap_or(0)) << 8
            | u32::from(chunk.get(2).copied().unwrap_or(0));
        out.push(digit(n, 18));
        out.push(digit(n, 12));
        out.push(if chunk.len() > 1 { digit(n, 6) } else { '=' });
        out.push(if chunk.len() > 2 { digit(n, 0) } else { '=' });
    }
}

/// The bytes, or none for anything that is not whole, padded base64.
pub fn decode(text: &str) -> Option<Vec<u8>> {
    let text = text.as_bytes();
    if text.is_empty() || !text.len().is_multiple_of(4) {
        return None;
    }
    let padding = text.iter().rev().take_while(|b| **b == b'=').count();
    if padding > 2 {
        return None;
    }
    let digits = &text[..text.len() - padding];
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for chunk in digits.chunks(4) {
        let mut n = 0u32;
        for b in chunk {
            let v = VALUES[*b as usize];
            if v == 255 {
                return None;
            }
            n = n << 6 | u32::from(v);
        }
        n <<= 6 * (4 - chunk.len());
        out.extend_from_slice(&n.to_be_bytes()[1..chunk.len()]);
    }
    Some(out)
}

/// The bytes of base64 as tokens carry it: `-` and `_` in the alphabet, and no padding.
pub fn decode_url(text: &str) -> Option<Vec<u8>> {
    let mut text = text.replace('-', "+").replace('_', "/");
    while !text.len().is_multiple_of(4) {
        text.push('=');
    }
    decode(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_round_trips_and_matches_the_rfc() {
        let encode = |b: &[u8]| {
            let mut s = String::new();
            encode_into(b, &mut s);
            s
        };
        for (plain, coded) in [
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(encode(plain.as_bytes()), coded);
            assert_eq!(decode(coded).unwrap(), plain.as_bytes());
        }
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(decode(&encode(&all)).unwrap(), all);
        for bad in ["", "Z", "Zg=", "Zg==Zg==", "====", "Z===", "Zm 9", "Zm9-"] {
            assert_eq!(decode(bad), None, "{bad:?}");
        }
        assert_eq!(decode_url("-_8").unwrap(), [0xfb, 0xff]);
        assert_eq!(decode_url("Zm9v").unwrap(), b"foo");
        assert_eq!(decode_url("Z"), None);
    }
}

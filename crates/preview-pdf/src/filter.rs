//! What is packed in a stream, as far as this crate has to read it itself: `FlateDecode` with its predictors. The rest is for
//! Windows alone.

use flate2::{Decompress, FlushDecompress, Status};

use crate::object::{Dict, Object};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packed {
    /// As it is.
    Plain,
    Flate,
    /// In another way.
    Other,
}

/// How it is packed, and the parameters to that.
pub fn how(dict: &Dict) -> (Packed, Dict) {
    let first = |name: &[u8]| match dict.get(name) {
        Object::Array(all) if all.len() > 1 => None,
        Object::Array(all) => Some(all.first().cloned().unwrap_or(Object::Null)),
        other => Some(other.clone()),
    };
    let filter = first(b"Filter");
    let parameters = first(b"DecodeParms").and_then(|p| p.dict().cloned());
    let packed = match filter {
        Some(Object::Null) => Packed::Plain,
        Some(Object::Name(name)) if name == b"FlateDecode" || name == b"Fl" => Packed::Flate,
        _ => Packed::Other,
    };
    (packed, parameters.unwrap_or_default())
}

/// How far it could be unpacked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Came {
    Whole,
    /// It ends too early, or something in it is wrong.
    Part,
    /// There is more than was wanted.
    Much,
}

/// Unpacks up to `most` bytes, and no more of what is wrong than what comes before that.
pub fn inflate(packed: &[u8], most: usize) -> (Vec<u8>, Came) {
    let mut state = Decompress::new(true);
    let mut all = Vec::with_capacity((packed.len() * 4).clamp(1 << 10, 1 << 20).min(most));
    loop {
        if all.len() >= most {
            return (all, Came::Much);
        }
        if all.len() == all.capacity() {
            all.reserve_exact(all.len().max(1 << 10).min(most - all.len()));
        }
        let (read, made) = (state.total_in(), all.len());
        let rest = &packed[read as usize..];
        match state.decompress_vec(rest, &mut all, FlushDecompress::None) {
            Ok(Status::StreamEnd) => return (all, Came::Whole),
            Ok(_) if state.total_in() > read || all.len() > made => {}
            _ => return (all, Came::Part),
        }
    }
}

/// Undoes what was done to the rows before they were packed. None if it cannot be so.
pub fn unpredict(bytes: Vec<u8>, how: &Dict) -> Option<Vec<u8>> {
    let of = |name: &[u8], or: i64| {
        let n = how.get(name).int().unwrap_or(or);
        usize::try_from(n)
            .ok()
            .filter(|n| (1..=1 << 20).contains(n))
    };
    let predictor = how.get(b"Predictor").int().unwrap_or(1);
    if predictor <= 1 {
        return Some(bytes);
    }
    let (colors, bits, columns) = (
        of(b"Colors", 1)?,
        of(b"BitsPerComponent", 8)?,
        of(b"Columns", 1)?,
    );
    let dot = (colors * bits).div_ceil(8);
    let row = (colors * bits).checked_mul(columns)?.div_ceil(8);
    if predictor == 2 {
        let mut bytes = bytes;
        if bits != 8 {
            return None;
        }
        for row in bytes.chunks_mut(row) {
            for at in dot..row.len() {
                row[at] = row[at].wrapping_add(row[at - dot]);
            }
        }
        return Some(bytes);
    }
    let mut all: Vec<u8> = Vec::with_capacity(bytes.len());
    // A row is as long as is said there, but there is no more of one than came.
    let mut above = vec![0; row.min(bytes.len())];
    for line in bytes.chunks(row + 1) {
        let mut is = line[1..].to_vec();
        for at in 0..is.len() {
            let left = if at >= dot { is[at - dot] } else { 0 };
            let corner = if at >= dot { above[at - dot] } else { 0 };
            let add = match line[0] {
                0 => 0,
                1 => left,
                2 => above[at],
                3 => ((u16::from(left) + u16::from(above[at])) / 2) as u8,
                4 => paeth(left, above[at], corner),
                _ => return None,
            };
            is[at] = is[at].wrapping_add(add);
        }
        all.extend(&is);
        above = is;
    }
    Some(all)
}

fn paeth(left: u8, above: u8, corner: u8) -> u8 {
    let [a, b, c] = [left, above, corner].map(i16::from);
    let to = |x: i16| (a + b - c - x).abs();
    if to(a) <= to(b) && to(a) <= to(c) {
        left
    } else if to(b) <= to(c) {
        above
    } else {
        corner
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn pack(bytes: &[u8]) -> Vec<u8> {
        let mut to = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        to.write_all(bytes).unwrap();
        to.finish().unwrap()
    }

    #[test]
    fn it_ends_with_what_is_wrong_or_too_much() {
        let bytes: Vec<u8> = (0..300_000_u32)
            .flat_map(|n| n.wrapping_mul(n).to_le_bytes())
            .collect();
        let packed = pack(&bytes);
        assert_eq!(inflate(&packed, 1 << 24), (bytes.clone(), Came::Whole));
        let (part, came) = inflate(&packed, 1_000);
        assert!(came == Came::Much && part == bytes[..part.len()] && part.len() <= 1_000);
        let (part, came) = inflate(&packed[..packed.len() / 2], 1 << 24);
        assert!(came == Came::Part && !part.is_empty() && bytes.starts_with(&part));
        assert_eq!(inflate(b"no such thing", 100).1, Came::Part);
        assert_eq!(inflate(b"", 100), (vec![], Came::Part));
        let zeros = pack(&vec![0; 50 << 20]);
        assert_eq!(inflate(&zeros, 1 << 20).1, Came::Much);
    }

    #[test]
    fn rows_come_out_as_they_were() {
        let how = |predictor| {
            let int = |n| Object::Int(n);
            Dict(vec![
                (b"Predictor".to_vec(), int(predictor)),
                (b"Columns".to_vec(), int(3)),
            ])
        };
        let rows =
            b"\x00\x01\x02\x03\x01\x01\x01\x01\x02\x01\x01\x01\x03\x02\x02\x02\x04\x01\x01\x01";
        let is = unpredict(rows.to_vec(), &how(12)).unwrap();
        assert_eq!(is[..9], [1, 2, 3, 1, 2, 3, 2, 3, 4]);
        assert_eq!(is[9..12], [3, 5, 6]);
        assert_eq!(is[12..], [4, 6, 7]);
        assert_eq!(
            unpredict(vec![1, 1, 1, 2, 0, 1], &how(2)).unwrap(),
            [1, 2, 3, 2, 2, 3]
        );
        assert_eq!(unpredict(vec![9, 1, 1, 2], &how(15)), None);
        assert_eq!(unpredict(vec![9, 1], &how(1)).unwrap(), [9, 1]);
        // The last one ends too early.
        let part = unpredict(vec![0, 1, 2, 3, 2, 1, 1], &how(12)).unwrap();
        assert_eq!(part, [1, 2, 3, 2, 3]);
        let mut long = how(15);
        for name in [&b"Columns"[..], b"Colors", b"BitsPerComponent"] {
            long.set(name, Object::Int(1 << 20));
        }
        assert_eq!(unpredict(vec![1, 5, 5], &long).unwrap(), [5, 5]);
    }
}

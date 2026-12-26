use std::io::{Read, Result};

use super::{broken, CLOSE};

/// One frame from the server: whether it is its message's last, its kind and its data, `most` bytes of it.
pub(super) fn read(stream: &mut impl Read, most: usize) -> Result<(bool, u8, Vec<u8>)> {
    let mut two = [0; 2];
    stream.read_exact(&mut two)?;
    let (last, kind) = (two[0] & 0x80 != 0, two[0] & 0x0f);
    if two[0] & 0x70 != 0 || two[1] & 0x80 != 0 {
        return Err(broken("a frame nobody agreed to"));
    }
    let length = match two[1] {
        126 => {
            let mut length = [0; 2];
            stream.read_exact(&mut length)?;
            u16::from_be_bytes(length).into()
        }
        127 => {
            let mut length = [0; 8];
            stream.read_exact(&mut length)?;
            u64::from_be_bytes(length)
        }
        length => length.into(),
    };
    if kind >= CLOSE && (!last || length > 125) {
        return Err(broken("too much for its kind"));
    }
    let length = usize::try_from(length).ok().filter(|l| *l <= most);
    let mut data = vec![0; length.ok_or(broken("too long"))?];
    stream.read_exact(&mut data)?;
    Ok((last, kind, data))
}

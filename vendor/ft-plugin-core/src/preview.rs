//! The path that goes with [`crate::process::ToProcess::Preview`]: the payload of the frame, two bytes for each unit of UTF-16,
//! the low one first. A name on a Windows drive need not be text, so it is not in the JSON.

/// The payload for `path`.
pub fn payload(path: &[u16]) -> Vec<u8> {
    path.iter().flat_map(|unit| unit.to_le_bytes()).collect()
}

/// The path in `payload`; what is left of half a unit is passed over.
pub fn path(payload: &[u8]) -> Vec<u16> {
    payload.as_chunks::<2>().0.iter().map(|unit| u16::from_le_bytes(*unit)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_that_is_no_text_comes_back_as_it_was() {
        let odd = [0x43, 0x3A, 0x5C, 0xD83D, 0x61, 0x6587];
        assert_eq!(path(&payload(&odd)), odd);
        assert_eq!(payload(&[0x6587]), [0x87, 0x65]);
        assert_eq!(path(&[0x61, 0, 0x62]), [0x61]);
    }
}

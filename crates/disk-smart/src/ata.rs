//! What `IOCTL_STORAGE_PREDICT_FAILURE` gives for SATA: whether the disk expects to fail, and the page of its SMART
//! attributes. What an attribute means is not said here: it is another thing with each maker.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attribute {
    pub id: u8,
    pub flags: u16,
    pub now: u8,
    pub worst: u8,
    pub raw: [u8; 6],
}

/// Whether the disk expects to fail. None when the answer is too short.
pub fn fails(answer: &[u8]) -> Option<bool> {
    Some(u32::from_le_bytes(*answer.first_chunk()?) != 0)
}

/// None when the 512 bytes are no page of attributes: its bytes do not add up to nothing, as the standard has it, or one
/// attribute is there twice.
pub fn attributes(answer: &[u8]) -> Option<Vec<Attribute>> {
    let page = answer.get(4..516)?;
    let sum = page.iter().fold(0_u8, |sum, b| sum.wrapping_add(*b));
    if sum != 0 || page.iter().all(|b| *b == page[0]) {
        return None;
    }
    let of = |a: &[u8; 12]| Attribute {
        id: a[0],
        flags: u16::from_le_bytes([a[1], a[2]]),
        now: a[3],
        worst: a[4],
        raw: std::array::from_fn(|i| a[5 + i]),
    };
    let all = page[2..362]
        .as_chunks::<12>()
        .0
        .iter()
        .filter(|a| a[0] != 0);
    let all: Vec<_> = all.map(of).collect();
    let once = (1..all.len()).all(|i| all[..i].iter().all(|a| a.id != all[i].id));
    (once && !all.is_empty()).then_some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(ids: &[u8]) -> Vec<u8> {
        let mut all = vec![0; 516];
        for (i, id) in ids.iter().enumerate() {
            all[6 + 12 * i..][..12].copy_from_slice(&[*id, 0x33, 0, 100, 99, 8, 0, 0, 0, 0, 1, 0]);
        }
        let sum = all[4..].iter().fold(0_u8, |sum, b| sum.wrapping_add(*b));
        all[515] = sum.wrapping_neg();
        all
    }

    #[test]
    fn the_attributes_are_read_if_the_page_is_whole() {
        let good = answer(&[5, 197]);
        assert_eq!(fails(&good), Some(false));
        let all = attributes(&good).unwrap();
        let first = Attribute {
            id: 5,
            flags: 0x33,
            now: 100,
            worst: 99,
            raw: [8, 0, 0, 0, 0, 1],
        };
        assert_eq!((all.len(), all[0], all[1].id), (2, first, 197));

        let mut torn = good.clone();
        torn[40] ^= 1;
        assert_eq!(attributes(&torn), None);
        assert_eq!(attributes(&good[..515]), None);
    }

    #[test]
    fn what_is_no_page_of_attributes_is_none() {
        assert_eq!(attributes(&answer(&[])), None);
        assert_eq!(attributes(&answer(&[5, 5])), None);
        assert_eq!(attributes(&[0; 516]), None);
        assert_eq!(fails(&[1, 0, 0]), None);
        assert_eq!(fails(&[1, 0, 0, 0]), Some(true));
    }
}

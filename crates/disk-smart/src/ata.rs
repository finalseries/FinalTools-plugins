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

/// Whether the disk has platters that turn, in a `DEVICE_SEEK_PENALTY_DESCRIPTOR`.
pub fn turns(answer: &[u8]) -> Option<bool> {
    let word = |at: usize| {
        answer
            .get(at..)?
            .first_chunk()
            .copied()
            .map(u32::from_le_bytes)
    };
    let (version, size) = (word(0)?, word(4)?);
    let holds = version == 12 && size == 12 && answer.len() >= 12;
    match answer.get(8)? {
        0 if holds => Some(false),
        1 if holds => Some(true),
        _ => None,
    }
}

/// How much of an SSD's life is used, in percent, by the standard's own page of device statistics (07h). None when the disk
/// does not say that it has it and that it holds.
pub fn used(page: &[u8]) -> Option<u8> {
    let page: &[u8; 512] = page.try_into().ok()?;
    let holds = page[15] & 0xc0 == 0xc0;
    (page[2] == 7 && page[..2] != [0, 0] && holds).then_some(page[8])
}

/// The count of a hard disk's sectors in the raw value. What is above it is something else with some makers: with nothing
/// but that it is not known to be none. All ones is no count.
pub fn count(of: &Attribute) -> Option<u16> {
    let count = u16::from_le_bytes([of.raw[0], of.raw[1]]);
    let odd = of.raw[..4] == [0xff; 4] || count == 0 && of.raw[2..] != [0; 4];
    (!odd).then_some(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_used_is_taken_only_when_the_disk_says_it_holds() {
        let mut page = [0; 512];
        (page[0], page[2], page[8], page[15]) = (1, 7, 12, 0xc0);
        assert_eq!(used(&page), Some(12));
        for (at, wrong) in [(0, 0), (2, 5), (15, 0x80), (15, 0x40)] {
            let mut odd = page;
            odd[at] = wrong;
            assert_eq!(used(&odd), None);
        }
        assert_eq!(used(&page[..511]), None);
    }

    #[test]
    fn a_count_is_none_only_when_all_of_it_is() {
        let of = |raw: [u8; 6]| {
            count(&Attribute {
                id: 5,
                flags: 0,
                now: 100,
                worst: 100,
                raw,
            })
        };
        assert_eq!(of([0; 6]), Some(0));
        assert_eq!(of([8, 1, 3, 0, 0, 0]), Some(264));
        assert_eq!(of([0, 0, 1, 0, 0, 0]), None);
        assert_eq!(of([0xff, 0xff, 0xff, 0xff, 0, 0]), None);
    }

    #[test]
    fn a_disk_that_turns_says_so() {
        let of = |turns| [12, 0, 0, 0, 12, 0, 0, 0, turns, 0, 0, 0];
        assert_eq!((turns(&of(1)), turns(&of(0))), (Some(true), Some(false)));
        assert_eq!((turns(&of(1)[..9]), turns(&[0; 12])), (None, None));
        assert_eq!((turns(&[0xff; 12]), turns(&of(2))), (None, None));
    }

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

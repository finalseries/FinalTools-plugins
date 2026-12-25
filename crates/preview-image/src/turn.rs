//! Which way up a picture is: the eight ways a camera notes, and where the note is.
//! <https://www.cipa.jp/std/documents/e/DC-008-2012_E.pdf>

/// How a picture is stored. The number is the one in the file, from 1 to 8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn(u8);

impl Turn {
    pub const NONE: Turn = Turn(1);

    /// Any other number says nothing.
    pub fn of(number: u32) -> Turn {
        Turn::exactly(number).unwrap_or(Turn::NONE)
    }

    pub fn exactly(number: u32) -> Option<Turn> {
        (1..=8).contains(&number).then_some(Turn(number as u8))
    }

    pub fn number(self) -> u8 {
        self.0
    }

    /// Its rows are seen as columns.
    pub fn swaps(self) -> bool {
        self.0 >= 5
    }

    /// The end of a row, as it is stored, is seen first.
    pub fn flips_rows(self) -> bool {
        matches!(self.0, 2 | 3 | 7 | 8)
    }

    /// The last row that is stored is seen first.
    pub fn flips_columns(self) -> bool {
        matches!(self.0, 3 | 4 | 6 | 7)
    }

    /// A size as it is seen of one as it is stored, and the other way round.
    pub fn size<T>(self, (w, h): (T, T)) -> (T, T) {
        if self.swaps() {
            (h, w)
        } else {
            (w, h)
        }
    }
}

const TAG: u16 = 274;
/// <https://www.color.org/ICC1v42_2006-05.pdf>, annex B.
const PROFILE: u16 = 34_675;

/// Reads the numbers of a TIFF, which is also what a camera's notes are.
#[derive(Clone, Copy)]
pub struct Order(bool);

impl Order {
    /// By the first four bytes.
    pub fn of(head: &[u8]) -> Option<Order> {
        match head.get(..4)? {
            [b'I', b'I', 42, 0] => Some(Order(false)),
            [b'M', b'M', 0, 42] => Some(Order(true)),
            _ => None,
        }
    }

    pub fn short(self, bytes: &[u8], at: usize) -> Option<u16> {
        let bytes = *bytes.get(at..)?.first_chunk()?;
        Some(if self.0 {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        })
    }

    pub fn long(self, bytes: &[u8], at: usize) -> Option<u32> {
        let bytes = *bytes.get(at..)?.first_chunk()?;
        Some(if self.0 {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    }

    /// What the entries of a directory, of 12 bytes each, say of it.
    pub fn turn(self, entries: &[u8]) -> Option<Turn> {
        let entry = self.entry(entries, TAG)?;
        // One short number, which stands in the entry itself.
        let is_one = self.short(entry, 2)? == 3 && self.long(entry, 4)? == 1;
        is_one
            .then(|| self.short(entry, 8))
            .flatten()
            .map(|n| Turn::of(n.into()))
    }

    /// Where they say that a colour profile is, and how long that.
    pub fn profile(self, entries: &[u8]) -> Option<(u32, u32)> {
        let entry = self.entry(entries, PROFILE)?;
        Some((self.long(entry, 8)?, self.long(entry, 4)?))
    }

    fn entry(self, entries: &[u8], tag: u16) -> Option<&[u8]> {
        let mut all = entries.as_chunks::<12>().0.iter();
        all.find(|e| self.short(*e, 0) == Some(tag)).map(|e| &e[..])
    }
}

/// What a camera's notes say, with or without the word before them.
pub fn noted(notes: &[u8]) -> Turn {
    let notes = notes.strip_prefix(b"Exif\0\0").unwrap_or(notes);
    let turn = || {
        let order = Order::of(notes)?;
        let at = order.long(notes, 4)? as usize;
        let count = usize::from(order.short(notes, at)?);
        let entries = notes.get(at + 2..)?;
        order.turn(&entries[..entries.len().min(count * 12)])
    };
    turn().unwrap_or(Turn::NONE)
}

/// Notes that say only this.
#[cfg(test)]
pub fn notes(number: u16, big: bool) -> Vec<u8> {
    let short = |n: u16| {
        if big {
            n.to_be_bytes()
        } else {
            n.to_le_bytes()
        }
    };
    let long = |n: u32| {
        if big {
            n.to_be_bytes()
        } else {
            n.to_le_bytes()
        }
    };
    let mut notes = if big {
        b"MM\0*".to_vec()
    } else {
        b"II*\0".to_vec()
    };
    notes.extend(long(8));
    notes.extend(short(2));
    // The width comes first.
    for (tag, value) in [(256, 5), (TAG, number)] {
        notes.extend(short(tag));
        notes.extend(short(3));
        notes.extend(long(1));
        notes.extend(short(value));
        notes.extend([0, 0]);
    }
    notes.extend(long(0));
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_say_which_way_up() {
        for number in 0..=12 {
            let turn = Turn::of(number.into());
            assert_eq!(turn == Turn::NONE, !(2..=8).contains(&number));
            for big in [false, true] {
                let mut with = b"Exif\0\0".to_vec();
                with.extend(notes(number, big));
                assert_eq!(noted(&notes(number, big)), turn);
                assert_eq!(noted(&with), turn);
                for n in 0..with.len() {
                    // Broken off: it says that, or nothing.
                    let is = noted(&with[..n]);
                    assert!(is == turn || is == Turn::NONE, "{n}");
                }
            }
        }
    }

    #[test]
    fn notes_that_are_no_notes_say_nothing() {
        let mut far = notes(6, false);
        far[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        // Two of them, and one that is no short number.
        let mut two = notes(6, false);
        two[26..30].copy_from_slice(&2_u32.to_le_bytes());
        let mut long = notes(6, false);
        long[24] = 4;
        for bad in [far, two, long, vec![], vec![0xFF; 200]] {
            assert_eq!(noted(&bad), Turn::NONE);
        }
    }
}

//! What can be said of a name only by who sees all of it. Of a very long one no more than its beginning and its end is kept,
//! and which letters it is in is known only later: so this is found out for every encoding it can make a difference in.

use std::sync::LazyLock;

use preview_text::encoding::Encoding;

use crate::list::LAST;

/// Those with letters of several bytes. In the first three `\` may be one of them.
const SEVERAL: [Encoding; 4] = [
    Encoding::BIG5,
    Encoding::GB18030,
    Encoding::SHIFT_JIS,
    Encoding::EUC_KR,
];
/// Those and all the others, where every `/`, `\` and `.` is what it looks like.
pub(crate) const WAYS: usize = SEVERAL.len() + 1;

/// Which bytes begin a letter of two.
#[derive(Clone, Debug)]
pub(crate) struct Leads {
    /// The first bytes that `\` may follow within a letter.
    pub before_slash: [bool; 256],
    /// All of them.
    pub pairs: [bool; 256],
}

impl Leads {
    pub const NONE: Leads = Leads {
        before_slash: [false; 256],
        pairs: [false; 256],
    };

    pub fn of(encoding: Encoding) -> Leads {
        let mut leads = Leads::NONE;
        for byte in 0x80..=0xFF_u8 {
            let at = usize::from(byte);
            // Nothing is made of it as long as it may go on.
            leads.pairs[at] = encoding.decode(&[byte], true) == Default::default();
            let with = encoding.decode(&[byte, b'\\'], false);
            leads.before_slash[at] = leads.pairs[at] && !with.text.ends_with('\\');
        }
        leads
    }

    /// Whether these are one letter, or the one and the other half of a longer one. Whether it is one with any other byte
    /// makes no difference: that is no separator, and a letter begins behind it.
    pub fn is_two(&self, lead: u8, next: u8) -> bool {
        match next {
            b'\\' => self.before_slash[usize::from(lead)],
            0x80.. => self.pairs[usize::from(lead)],
            _ => false,
        }
    }
}

/// Which of the ways a name is read in that encoding.
pub(crate) fn way_of(encoding: Option<Encoding>) -> u8 {
    let at = SEVERAL.iter().position(|e| Some(*e) == encoding);
    at.unwrap_or(SEVERAL.len()) as u8
}

/// What was found out, a bit for each way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// It leads out of where it is unpacked to.
    pub(crate) odd: u8,
    /// Its last letter is a separator.
    pub(crate) folder: u8,
    /// The first of the last bytes that are kept is the second half of a letter.
    pub(crate) half: u8,
    /// Of all of its path, for each way: the same for two that are the same file of the same folder, whichever separators
    /// they have.
    pub(crate) hash: [u64; WAYS],
    /// Of all of it as it is written.
    pub(crate) exact: u64,
    /// It is the same in every encoding.
    pub(crate) is_ascii: bool,
}

/// Where one is in it, in one of the ways.
#[derive(Clone, Copy, Debug)]
struct Place {
    /// The byte before, if a letter began with it that may go on.
    lead: Option<u8>,
    /// How much of `..` there is since the last separator, or more than that.
    up: u8,
    is_odd: bool,
    is_folder: bool,
    /// Of all up to there, and of all up to the last separator.
    hash: u64,
    before: u64,
}

/// FNV-1a, from this on.
const BASIS: u64 = 0xCBF2_9CE4_8422_2325;

fn hash(before: u64, byte: u8) -> u64 {
    (before ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
}

impl Place {
    const FIRST: Place = Place {
        lead: None,
        up: 0,
        is_odd: false,
        is_folder: false,
        hash: BASIS,
        before: BASIS,
    };

    /// Behind one step of the path. Nothing at all and `.` are none.
    fn end(&mut self) {
        if self.up > 1 {
            self.before = hash(self.hash, b'/');
        }
        self.hash = self.before;
        self.is_odd |= self.up == 2;
        self.up = 0;
    }
}

/// Goes through a name, in pieces of any size.
#[derive(Clone, Debug)]
pub(crate) struct Walk {
    places: [Place; WAYS],
    /// For each of the last bytes in which ways it is the second half of a letter.
    halves: [u8; LAST],
    count: usize,
    exact: u64,
    is_ascii: bool,
}

impl Walk {
    pub fn new() -> Walk {
        Walk {
            places: [Place::FIRST; WAYS],
            halves: [0; LAST],
            count: 0,
            exact: BASIS,
            is_ascii: true,
        }
    }

    pub fn add(&mut self, piece: &[u8]) {
        static LEADS: LazyLock<[Leads; SEVERAL.len()]> = LazyLock::new(|| SEVERAL.map(Leads::of));
        let all = LEADS.iter().chain([&Leads::NONE]);
        for (way, (place, leads)) in self.places.iter_mut().zip(all).enumerate() {
            for (count, &byte) in (self.count..).zip(piece) {
                let half = &mut self.halves[count % LAST];
                *half &= !(1 << way);
                place.is_folder = false;
                if place
                    .lead
                    .take()
                    .is_some_and(|lead| leads.is_two(lead, byte))
                {
                    *half |= 1 << way;
                    place.up = 3;
                    place.hash = hash(place.hash, byte);
                    continue;
                }
                match byte {
                    b'/' | b'\\' => {
                        place.end();
                        place.is_folder = true;
                        continue;
                    }
                    b'.' => place.up = (place.up + 1).min(3),
                    _ => {
                        // In no encoding this is in a letter.
                        place.is_odd |= byte == b':';
                        place.up = 3;
                        place.lead = Some(byte);
                    }
                }
                place.hash = hash(place.hash, byte);
            }
        }
        self.count += piece.len();
        self.exact = piece.iter().fold(self.exact, |all, byte| hash(all, *byte));
        self.is_ascii &= piece.is_ascii();
    }

    /// For one with more bytes than those that are kept of its end.
    pub fn found(&self) -> Found {
        let mut places = self.places;
        places.iter_mut().for_each(Place::end);
        let bits = |is: fn(&Place) -> bool| {
            let bits = places.iter().rev();
            bits.fold(0, |all, place| all << 1 | u8::from(is(place)))
        };
        Found {
            odd: bits(|place| place.is_odd),
            folder: bits(|place| place.is_folder),
            half: self.halves[self.count % LAST],
            hash: places.map(|place| place.hash),
            exact: self.exact,
            is_ascii: self.is_ascii,
        }
    }
}

//! What is asked of the process that reads a PDF, and what it says: a word in JSON, and before that of a page its dots.

use safe_read::Ask;
use serde::{Deserialize, Serialize};

/// The most pages there are of a file. The rest is not looked for.
pub const PAGES: usize = 5_000;
/// The most points a page may be wide or high.
pub const POINTS: f64 = 14_400.0;
/// The most dots of one page that are made at once.
pub const DOTS: u64 = 24_000_000;
/// The most dots that one row of them may have.
pub const WIDE: u32 = 16_384;

/// A part of a page that is `size` dots wide and high in all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Draw {
    /// From 0 on.
    pub page: u32,
    pub size: (u32, u32),
    pub at: (u32, u32),
    /// How much from there on.
    pub area: (u32, u32),
}

impl Draw {
    pub fn all(page: u32, size: (u32, u32)) -> Draw {
        Draw {
            page,
            size,
            at: (0, 0),
            area: size,
        }
    }

    pub fn ask(&self) -> Ask {
        let all = [
            self.page,
            self.size.0,
            self.size.1,
            self.at.0,
            self.at.1,
            self.area.0,
            self.area.1,
        ];
        let numbers = all.iter().flat_map(|n| n.to_le_bytes());
        Ask::from([0].into_iter().chain(numbers).collect::<Vec<u8>>())
    }

    /// Whether it is a part of that page, and no more than may be made at once.
    pub fn is_fair(&self) -> bool {
        let fits = |at: u32, length: u32, all: u32| {
            length > 0 && at.checked_add(length).is_some_and(|end| end <= all)
        };
        let ((w, h), (x, y)) = (self.area, self.at);
        fits(x, w, self.size.0)
            && fits(y, h, self.size.1)
            && w <= WIDE
            && u64::from(w) * u64::from(h) <= DOTS
    }
}

/// Opens a file that says [`Said::Locked`].
pub fn unlock(password: &str) -> Ask {
    let mut bytes = Vec::with_capacity(1 + password.len());
    bytes.push(1);
    bytes.extend(password.as_bytes());
    Ask::from(bytes)
}

pub(crate) enum Asked<'a> {
    Draw(Draw),
    Unlock(&'a str),
}

pub(crate) fn asked(ask: &Ask) -> Option<Asked<'_>> {
    let (kind, rest) = ask.bytes().split_first()?;
    match kind {
        0 => {
            let (numbers, more) = rest.as_chunks::<4>();
            let [page, w, h, x, y, wide, high] = <[[u8; 4]; 7]>::try_from(numbers)
                .ok()?
                .map(u32::from_le_bytes);
            more.is_empty().then_some(Asked::Draw(Draw {
                page,
                size: (w, h),
                at: (x, y),
                area: (wide, high),
            }))
        }
        1 => std::str::from_utf8(rest).ok().map(Asked::Unlock),
        _ => None,
    }
}

/// The last part of each answer, and of what is there at once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Said {
    /// Nothing is known of it before it is unlocked. More than so many bytes of a password (in UTF-8) do not count.
    Locked { most: u32 },
    /// That was not the password.
    Wrong,
    /// It is open, but no page of it can be shown.
    Broken,
    /// Pages one after another from this one on, and what is known of the file by now. The first ones may come again.
    Pages {
        first: u32,
        pages: Vec<Page>,
        about: About,
    },
    /// The parts before this one are its dots, blue first, row by row from the top.
    Drawn(Drawn),
    /// That page cannot be shown.
    Lost(Lost),
}

impl Said {
    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Said> {
        serde_json::from_slice(bytes).ok()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Page {
    /// As it is seen, in points.
    Size(f64, f64),
    Lost(Lost),
}

/// Why a page is not there.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Lost {
    Damaged,
    /// It is wider or higher than [`POINTS`]: so much.
    Large(f64, f64),
    /// A picture in it takes more memory than there may be.
    Memory,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drawn {
    /// Something of it could not be read.
    pub is_unsure: bool,
    /// A file is attached to it.
    pub has_files: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    /// How many pages the file has. None while that is not known, or if it never will be.
    pub total: Option<u64>,
    /// All pages that are to be had were told.
    pub is_whole: bool,
    /// Something of the file is not there.
    pub is_damaged: bool,
    /// Files are attached to it.
    pub has_files: bool,
    /// It is a form that needs a program of its own. What is seen is what the file has for all others.
    pub is_dynamic: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_asked_is_heard_and_nothing_else_is() {
        let draw = Draw {
            page: 7,
            size: (100, 200),
            at: (10, 20),
            area: (90, 180),
        };
        assert!(matches!(asked(&draw.ask()), Some(Asked::Draw(d)) if d == draw));
        assert!(draw.is_fair());
        assert!(matches!(
            asked(&unlock("中 文")),
            Some(Asked::Unlock("中 文"))
        ));
        for wrong in [&b""[..], &[0], &[0; 28], &[0; 30], &[1, 255], &[2]] {
            assert!(asked(&Ask::new(wrong)).is_none(), "{wrong:?}");
        }
        for wrong in [
            Draw {
                at: (11, 20),
                ..draw
            },
            Draw {
                at: (u32::MAX, 20),
                ..draw
            },
            Draw {
                area: (0, 1),
                ..draw
            },
            Draw::all(0, (WIDE + 1, 1)),
            Draw::all(0, (6_000, 4_001)),
        ] {
            assert!(!wrong.is_fair(), "{wrong:?}");
        }
        assert!(Draw::all(0, (6_000, 4_000)).is_fair());
    }
}

//! The order Windows has names in: `2` before `10`, and large letters among small ones.

use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::Globalization::{
    LCMapStringEx, LCMAP_SORTKEY, NORM_IGNORECASE, SORT_DIGITSASNUMBERS,
};

/// The keys of all names of one folder are of no more letters together than this.
const LETTERS: usize = 8 << 20;
/// So many letters of a name count, or fewer where there are very many names.
const LONG: usize = 4_096;

/// How keys are made of the names of one folder.
#[derive(Clone, Copy)]
pub(crate) struct Keys {
    most: usize,
}

impl Keys {
    pub fn new(count: usize) -> Keys {
        Keys {
            most: (LETTERS / count.max(1)).min(LONG),
        }
    }

    /// The keys have the order of the names, and take far less time to compare.
    pub fn of(self, name: &str) -> Box<[u8]> {
        // The name, and room for its key.
        thread_local!(static USED: RefCell<(Vec<u16>, Vec<u16>)> = RefCell::default());
        USED.with_borrow_mut(|(wide, room)| {
            wide.clear();
            wide.extend(name.encode_utf16().take(self.most));
            let how = LCMAP_SORTKEY | (SORT_DIGITSASNUMBERS | NORM_IGNORECASE).0;
            let mut long = wide.len() * 8 + 64;
            for _ in 0..2 {
                if room.len() < long {
                    room.resize(long, 0);
                }
                let (person, none) = (PCWSTR::null(), LPARAM(0));
                // SAFETY: both texts outlive the call. For a key the length of the second is taken in bytes, of which there
                // are twice as many as is said.
                let made = |to| unsafe { LCMapStringEx(person, how, wide, to, None, None, none) };
                let bytes = usize::try_from(made(Some(&mut room[..]))).unwrap_or(0);
                if bytes > 0 || wide.is_empty() {
                    let key = room[..bytes.div_ceil(2)].iter();
                    return key.flat_map(|two| two.to_le_bytes()).take(bytes).collect();
                }
                long = usize::try_from(made(None)).unwrap_or(0);
            }
            Box::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(names: &[&str]) -> Vec<String> {
        let mut all: Vec<String> = names.iter().map(|name| (*name).into()).collect();
        all.sort_by_key(|name| Keys::new(names.len()).of(name));
        all
    }

    #[test]
    fn numbers_and_large_letters_are_as_in_file_explorer() {
        assert_eq!(
            sorted(&["b", "a10.txt", "", "C", "a2.txt", "A3.txt"]),
            ["", "a2.txt", "A3.txt", "a10.txt", "b", "C"]
        );
        let long = "名".repeat(LONG + 1);
        assert_eq!(sorted(&[&long, "1"]), ["1", &long]);
        // One whose key needs more room than is thought of first.
        let marks = "a\u{301}\u{302}\u{303}\u{304}".repeat(LONG / 5);
        assert!(!Keys::new(1).of(&marks).is_empty());
    }

    #[test]
    fn very_many_names_have_short_keys() {
        let keys = Keys::new(LETTERS / 2);
        assert_eq!(keys.of("ab1"), keys.of("ab2"));
        assert_ne!(keys.of("a"), keys.of("b"));
    }
}

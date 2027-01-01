//! What this program switched off and is still off, as somebody is about to remove it (SM-REQ-737 to 740). It is only
//! read: nothing is switched and no record goes, whatever the person says then.

use std::time::Duration;

use super::item::{may_read, Awake};
use super::records::{Entry, Records};
use super::sys::{caseless, Roots};
use super::{Key, Origin};
use crate::disk::Folder;
use crate::metrics::outside::{Outside, LONG};
use crate::metrics::sys::device::Power;
use crate::metrics::sys::file::{self, Place};
use crate::metrics::sys::plug;

#[derive(Clone, Debug, PartialEq)]
pub struct Left {
    pub origin: Origin,
    pub name: Outside,
    /// Whether there is still something of that name, unless that cannot be told.
    pub is_there: Option<bool>,
    /// Whether it is still off by this program is not known: the switch cannot be read.
    pub is_unsure: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct All {
    pub items: Vec<Left>,
    /// There may be more, of which the records do not say anything that this version can read.
    pub has_more: bool,
}

/// Another program has them for a moment, such as one that looks for viruses.
const TRIES: u32 = 10;

pub fn read(roots: &Roots, folder: &Folder, awake: &Awake) -> All {
    let mut records = Records::read(folder);
    for _ in 1..TRIES {
        if records != Records::Busy {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        records = Records::read(folder);
    }
    let Records::Known(book) = records else {
        return All {
            has_more: true,
            ..All::default()
        };
    };
    let files = [Origin::UserFolder, Origin::MachineFolder].map(|of| (of, names(roots, of, awake)));
    let is_there = |key: &Key| match key.origin.is_folder() {
        false => roots.value(key).ok().map(|value| value.is_some()),
        true => {
            let (_, names) = files.iter().find(|(of, _)| *of == key.origin)?;
            let name = caseless(&key.name);
            Some(names.as_ref()?.iter().any(|n| caseless(n) == name))
        }
    };
    let left = |entry: &Entry| {
        // Of two of one name the last counts.
        if !std::ptr::eq(book.find(&entry.key)?, entry) {
            return None;
        }
        let is_unsure = match roots.saved(&entry.key) {
            Ok(saved) if saved == entry.wrote => false,
            Ok(_) => return None,
            Err(_) => true,
        };
        Some(Left {
            origin: entry.key.origin,
            name: Outside::new(&entry.key.name, LONG),
            is_there: is_there(&entry.key),
            is_unsure,
        })
    };
    let mut items: Vec<Left> = book.entries().filter_map(left).collect();
    items.sort_by_cached_key(|i| (i.name.shown().to_lowercase(), i.origin as u32));
    All {
        items,
        has_more: book.has_unknown(),
    }
}

/// What there is in the folder, if that is known without waking a disk.
fn names(roots: &Roots, of: Origin, awake: &Awake) -> Option<Vec<Vec<u16>>> {
    let folder = plug::native(roots.folder(of)?)?;
    may_read(&folder, awake).ok()?;
    Some(file::list(&folder).ok()?.unwrap_or_default())
}

/// The disk of that folder is at work: what is in it was read a moment ago. Of the others nobody knows here.
pub fn awake_beside(folder: &Folder) -> Awake {
    let path: Vec<u16> = folder.path().to_string_lossy().encode_utf16().collect();
    let own = plug::native(&path).map(|path| file::place(&path));
    std::sync::Arc::new(move |volume| match &own {
        Some(Place::Volume(own)) if own == volume => Power::On,
        _ => Power::Unknown,
    })
}

#[cfg(test)]
mod tests {
    use super::super::records::tests::{entry, key};
    use super::super::records::{Book, FILE};
    use super::super::switch::{Saved, BINARY};
    use super::super::sys::TEXT;
    use super::*;
    use crate::disk::tests::Temp;

    fn off(roots: &Roots, entry: &Entry) {
        let Saved::Value(BINARY, bytes) = &entry.wrote else {
            panic!("it is off by a value");
        };
        roots.turn(&entry.key, Some((BINARY, bytes)));
    }

    #[test]
    fn those_that_are_still_off_by_it_are_told_and_nothing_changes() {
        let temp = Temp::new();
        let roots = Roots::apart(&temp.0);
        let folder = Folder::new(temp.0.join("data"));
        let [here, gone, other] =
            [("here", 1), ("Gone", 2), ("other", 3)].map(|(n, at)| entry(n, at));
        for one in [&here, &gone] {
            off(&roots, one);
        }
        // Somebody else has switched that one since.
        roots.turn(&other.key, Some((BINARY, &[2; 12])));
        roots.plant(&here.key, Some((TEXT, &[b'x', 0, 0, 0])));
        let mut file = entry("tool.lnk", 4);
        file.key = Key::new(Origin::UserFolder, &file.key.name);
        off(&roots, &file);
        std::fs::write(temp.0.join("user").join("TOOL.lnk"), "x").unwrap();
        let book = [here, gone, other, file];
        let book = book.into_iter().fold(Book::default(), |b, e| b.with(e));
        book.save(&folder).unwrap();
        let before = std::fs::read(folder.path().join(FILE)).unwrap();

        let all = read(&roots, &folder, &awake_beside(&folder));
        let told = |i: &Left| (i.name.shown(), i.is_there, i.is_unsure);
        let told: Vec<_> = all.items.iter().map(told).collect();
        let is = |name: &str, is_there| (name.to_owned(), is_there, false);
        assert_eq!(
            told,
            [
                is("Gone", Some(false)),
                is("here", Some(true)),
                is("tool.lnk", Some(true))
            ]
        );
        assert!(!all.has_more);
        // A folder on a disk nobody knows of is not looked into.
        let nobody: Awake = std::sync::Arc::new(|_| Power::Unknown);
        let all = read(&roots, &folder, &nobody);
        assert_eq!(all.items[2].is_there, None);
        assert_eq!(std::fs::read(folder.path().join(FILE)).unwrap(), before);
        assert!(roots.saved(&key("Gone")).is_ok_and(|s| s != Saved::None));
    }

    #[test]
    fn records_that_say_nothing_are_told_of() {
        let temp = Temp::new();
        let roots = Roots::apart(&temp.0);
        let folder = Folder::new(temp.0.join("data"));
        let awake = awake_beside(&folder);
        assert_eq!(read(&roots, &folder, &awake), All::default());
        std::fs::create_dir(folder.path()).unwrap();
        std::fs::write(folder.path().join(FILE), "nothing").unwrap();
        let all = read(&roots, &folder, &awake);
        assert!(all.has_more && all.items.is_empty());
    }
}

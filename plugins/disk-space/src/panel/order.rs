//! In what order things stand: the largest first, but while they are being counted one passes another only once it is clearly
//! larger, or the rows would jump about under the pointer. The list and the rings have the same order.

use std::collections::HashMap;

use super::source::{Entry, Id, Kind, Reading};

/// Entries of a folder that are looked at. No more than 166 can have a slice, and the list shows 200.
pub const LOOK: usize = 400;
/// Those of a folder further out whose places are kept: no more can have a slice.
const PLACES: usize = 166;

/// What is in a folder.
#[derive(Default)]
pub struct Inside {
    pub entries: Vec<Entry>,
    /// There are more.
    pub more: bool,
}

/// How things stood in the last tree.
#[derive(Default)]
pub struct Orders {
    before: HashMap<Id, Vec<Id>>,
    now: HashMap<Id, Vec<Id>>,
}

impl Orders {
    /// What is in `folder`, the `open` one or one further out.
    pub fn inside(&mut self, reading: &dyn Reading, folder: Id, open: bool, done: bool) -> Inside {
        let mut entries = reading.children(folder, LOOK);
        let more = entries.len() == LOOK;
        entries.retain(|e| !is_nothing(e));
        if !done {
            entries = self.calm(folder, entries);
        }
        let places = if open { LOOK } else { PLACES };
        let ids = entries.iter().take(places).map(|e| e.id).collect();
        self.now.insert(folder, ids);
        Inside { entries, more }
    }

    /// `all`, which are the largest first, as they stood before as far as that is still nearly so.
    pub fn calm(&self, folder: Id, all: Vec<Entry>) -> Vec<Entry> {
        let now = self.now.get(&folder);
        let Some(before) = self.before.get(&folder).or(now) else {
            return all;
        };
        let places: HashMap<Id, usize> = before.iter().zip(0..).map(|(id, n)| (*id, n)).collect();
        let is_old = |e: &Entry| places.contains_key(&e.id);
        let (mut old, new): (Vec<_>, Vec<_>) = all.into_iter().partition(is_old);
        old.sort_by_key(|e| places[&e.id]);
        let mut out: Vec<Entry> = Vec::with_capacity(old.len() + new.len());
        for (entries, passes) in [(old, clearly as fn(u64, u64) -> bool), (new, |a, b| a > b)] {
            for entry in entries {
                let after = out.iter().rposition(|e| !passes(entry.size, e.size));
                out.insert(after.map_or(0, |n| n + 1), entry);
            }
        }
        out
    }

    /// The tree is made: how things stand in it is how they stood from here on. What is not on show is forgotten.
    pub fn next(&mut self) {
        self.before = std::mem::take(&mut self.now);
    }
}

/// By a tenth.
fn clearly(size: u64, than: u64) -> bool {
    size > than && u128::from(size) * 10 >= u128::from(than) * 11
}

/// A folder with nothing in it, or a link to one, such as the many that Windows has for old programs: no news here.
pub fn is_nothing(entry: &Entry) -> bool {
    entry.kind == Kind::Folder && entry.size == 0 && entry.files == 0 && !entry.denied
}

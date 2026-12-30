//! What was found in one folder, before it is put into the tree: which files are kept one by one is
//! decided here, without holding anything up.

use crate::tree::{Item, FOLDER, SMALL, TODO, WIDE};

/// So many files of a folder are kept one by one at most.
const MOST: usize = 100;
/// From this size on they are, among the largest [`MOST`].
const LARGE: u64 = 1 << 20;
/// These many of the largest are kept from [`FAIR`] on, so that a small folder shows what it has.
const FEW: usize = 8;
const FAIR: u64 = 64 << 10;

/// Whether the file that is the `n`th largest of its folder, from 0, is kept by itself. `near`: the
/// folder is one of the few right below where the scan began, which are looked at the most; there the
/// [`MOST`] largest are, however small.
fn is_kept(n: usize, size: u64, near: bool) -> bool {
    n < MOST && (near || size >= LARGE || (n < FEW && size >= FAIR))
}

#[derive(Default)]
pub struct Found {
    pub names: Vec<u8>,
    /// The folders, and after [`Found::finish`] everything else.
    pub items: Vec<Item>,
    files: Vec<Item>,
    small: Small,
    near: bool,
    /// A smaller file is not among the largest any more.
    floor: u64,
}

/// The files that are not kept one by one.
#[derive(Default)]
struct Small {
    size: u64,
    files: u32,
    /// The only one, as long as it is: "1 small file" would take as much room as its name.
    only: Option<Item>,
}

impl Found {
    pub fn begin(&mut self, near: bool) {
        self.names.clear();
        self.items.clear();
        self.files.clear();
        // One huge folder is no reason to hold on to its room.
        self.names.shrink_to(1 << 16);
        self.items.shrink_to(1 << 12);
        self.small = Small::default();
        self.near = near;
        self.floor = if near { 0 } else { FAIR };
    }

    /// `name` in UTF-16, two bytes each.
    pub fn folder(&mut self, name: &[u8], size: u64, enter: bool) {
        let item = self.item(name, size, 0, FOLDER | if enter { TODO } else { 0 });
        self.items.push(item);
    }

    pub fn file(&mut self, name: &[u8], size: u64) {
        if size < self.floor && self.small.files > 0 {
            self.small.add(size, None);
            return;
        }
        let item = self.item(name, size, 1, 0);
        if size < self.floor {
            self.small.add(size, Some(item));
            return;
        }
        self.files.push(item);
        // Sorted now and then only, so that a folder of a million files takes little time.
        if self.files.len() >= 2 * MOST {
            self.files
                .sort_unstable_by_key(|f| std::cmp::Reverse(f.size));
            self.floor = self.files[MOST - 1].size + 1;
            self.files
                .drain(MOST..)
                .for_each(|f| self.small.add(f.size, Some(f)));
        }
    }

    pub fn finish(&mut self) {
        self.files
            .sort_unstable_by_key(|f| std::cmp::Reverse(f.size));
        let near = self.near;
        let kept = self
            .files
            .iter()
            .enumerate()
            .take_while(|(n, f)| is_kept(*n, f.size, near));
        let kept = kept.count();
        self.files
            .drain(kept..)
            .for_each(|f| self.small.add(f.size, Some(f)));
        self.items.append(&mut self.files);
        let Small { size, files, only } = std::mem::take(&mut self.small);
        if files > 0 {
            let together = Item {
                size,
                files,
                name: 0,
                len: 0,
                flags: SMALL,
            };
            self.items.push(only.unwrap_or(together));
        }
    }

    fn item(&mut self, name: &[u8], size: u64, files: u32, flags: u16) -> Item {
        let at = self.names.len();
        let wide = !name.as_chunks::<2>().0.iter().all(|c| c[1] == 0);
        if wide {
            self.names.extend(name);
        } else {
            self.names
                .extend(name.as_chunks::<2>().0.iter().map(|c| c[0]));
        }
        // A name has 255 characters at most, and what is kept of a folder is far below 4 GB.
        let len = (self.names.len() - at) as u16;
        Item {
            size,
            files,
            name: at as u32,
            len,
            flags: flags | if wide { WIDE } else { 0 },
        }
    }
}

impl Small {
    /// `item` is needed only of the first.
    fn add(&mut self, size: u64, item: Option<Item>) {
        self.only = if self.files == 0 { item } else { None };
        self.size += size;
        self.files += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    /// Sizes of the files kept by themselves, and the rest together.
    fn sort_out(near: bool, sizes: impl Iterator<Item = u64>) -> (Vec<u64>, Option<(u64, u32)>) {
        let mut found = Found::default();
        found.begin(near);
        sizes.for_each(|s| found.file(&wide("a"), s));
        found.finish();
        let small = found
            .items
            .iter()
            .find(|i| i.flags & SMALL != 0)
            .map(|i| (i.size, i.files));
        let alone = found
            .items
            .iter()
            .filter(|i| i.flags & SMALL == 0)
            .map(|i| i.size);
        (alone.collect(), small)
    }

    #[test]
    fn keeps_the_largest_and_adds_up_the_rest() {
        let (alone, small) = sort_out(false, (1..=1000).map(|n| n * LARGE));
        assert_eq!(
            alone,
            (901..=1000).rev().map(|n| n * LARGE).collect::<Vec<_>>()
        );
        assert_eq!(small, Some((900 * 901 / 2 * LARGE, 900)));

        // The other way round, with equal ones.
        let (alone, small) = sort_out(false, (0..1000).map(|n| (1000 - n / 2) * LARGE));
        assert_eq!((alone.len(), small.unwrap().1), (100, 900));
    }

    #[test]
    fn a_small_folder_shows_a_few() {
        let (alone, small) = sort_out(false, (0..20).map(|_| FAIR));
        assert_eq!((alone.len(), small), (8, Some((12 * FAIR, 12))));
        assert_eq!(
            sort_out(false, [10, 20].into_iter()),
            (vec![], Some((30, 2)))
        );
        assert_eq!(sort_out(true, [10, 20].into_iter()), (vec![20, 10], None));
        assert_eq!(sort_out(true, (0..150).map(|_| 0)).1, Some((0, 50)));
    }

    #[test]
    fn a_single_small_one_keeps_its_name() {
        assert_eq!(sort_out(false, [10].into_iter()), (vec![10], None));
        assert_eq!(
            sort_out(false, [10, LARGE].into_iter()),
            (vec![LARGE, 10], None)
        );
    }
}

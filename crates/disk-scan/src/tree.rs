//! What is known, as compact as it gets: a drive has millions of entries. 32 bytes for each that is
//! kept, plus its name, and most names are there once only.
//!
//! The entries also are the list of what is still to be read: in the order they were found, which is
//! the upper folders first. So nothing else grows with the number of folders waiting.

use std::cmp::Reverse;

pub const FOLDER: u16 = 1;
pub const SMALL: u16 = 2;
/// Its name is in UTF-16. Without it, it is one byte for each character, all below 256.
pub const WIDE: u16 = 4;
/// A folder nobody began to read.
pub const TODO: u16 = 8;
const DENIED: u16 = 16;
/// Taken out. What is in it does not carry the mark.
const GONE: u16 = 32;

const NONE: u32 = u32::MAX;

/// One entry before it is in the tree; its name is in the text that comes with it.
#[derive(Clone, Copy)]
pub struct Item {
    pub size: u64,
    pub files: u32,
    pub name: u32,
    pub len: u16,
    pub flags: u16,
}

#[derive(Clone, Copy)]
struct Node {
    size: u64,
    files: u32,
    name: u32,
    parent: u32,
    /// The next one in the same folder.
    next: u32,
    /// The first one in this folder.
    first: u32,
    len: u16,
    flags: u16,
}

/// Nodes are added in blocks: one long row would be copied, with everybody waiting, when it is full.
const BLOCK: usize = 1 << 14;

pub struct Tree {
    nodes: Vec<Vec<Node>>,
    names: Names,
    /// Nobody looked yet whether the entries from here on are folders to read.
    looked: u32,
    /// Folders being read.
    busy: usize,
    /// So many ask that no other folder is read for now.
    pauses: usize,
    stopped: bool,
    /// Those below the root.
    folders: u64,
    denied: u64,
}

/// A folder to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Job {
    pub id: u32,
    /// How far below the root it is.
    pub depth: usize,
}

/// What is asked for of one entry.
pub struct About {
    pub flags: u16,
    pub name: String,
    pub size: u64,
    pub files: u64,
}

impl About {
    pub fn is_denied(&self) -> bool {
        self.flags & DENIED != 0
    }
}

impl Tree {
    pub fn new() -> Tree {
        let mut tree = Tree {
            nodes: Vec::new(),
            names: Names::new(),
            looked: 0,
            busy: 0,
            pauses: 0,
            stopped: false,
            folders: 0,
            denied: 0,
        };
        let root = Item {
            size: 0,
            files: 0,
            name: 0,
            len: 0,
            flags: FOLDER | TODO,
        };
        tree.add(NONE, &[], &root);
        tree
    }

    fn len(&self) -> u32 {
        let full = self.nodes.len().saturating_sub(1) * BLOCK;
        (full + self.nodes.last().map_or(0, Vec::len)) as u32
    }

    fn node(&self, id: u32) -> &Node {
        &self.nodes[id as usize / BLOCK][id as usize % BLOCK]
    }

    fn node_mut(&mut self, id: u32) -> &mut Node {
        &mut self.nodes[id as usize / BLOCK][id as usize % BLOCK]
    }

    /// The entry and the folders it is in, up to the root.
    fn upwards(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        std::iter::successors((id < self.len()).then_some(id), |id| {
            Some(self.node(*id).parent).filter(|p| *p != NONE)
        })
    }

    fn is_there(&self, id: u32) -> bool {
        id < self.len() && self.upwards(id).all(|i| self.node(i).flags & GONE == 0)
    }

    /// `None` when there is no number or no room for a name left; its size is counted all the same.
    fn add(&mut self, parent: u32, text: &[u8], item: &Item) -> Option<u32> {
        let id = self.len();
        if id >= NONE - BLOCK as u32 {
            return None;
        }
        let name = self
            .names
            .keep(&text[item.name as usize..][..item.len.into()])?;
        if self.nodes.last().is_none_or(|b| b.len() == BLOCK) {
            self.nodes.push(Vec::with_capacity(BLOCK));
        }
        let next = if parent == NONE {
            NONE
        } else {
            self.node(parent).first
        };
        let Item {
            size,
            files,
            len,
            flags,
            ..
        } = *item;
        let node = Node {
            size,
            files,
            name,
            parent,
            next,
            first: NONE,
            len,
            flags,
        };
        self.nodes.last_mut()?.push(node);
        if parent != NONE {
            self.node_mut(parent).first = id;
        }
        Some(id)
    }

    /// Puts what was found into the folder that is read, and onto the size of all it is in. Nothing
    /// happens once the folder was taken out or the scan was stopped. Says whether there is more to
    /// read now.
    pub fn put(&mut self, folder: u32, text: &[u8], items: &[Item]) -> bool {
        if self.stopped || !self.is_there(folder) {
            return false;
        }
        let (mut size, mut files, mut more) = (0, 0, false);
        for item in items {
            size += item.size;
            files += item.files;
            if self.add(folder, text, item).is_some() {
                self.folders += u64::from(item.flags & FOLDER != 0);
                more |= item.flags & TODO != 0;
            } else if item.flags & TODO != 0 {
                // It will not be read, so what is known of this one is not all.
                self.denied += 1;
                self.node_mut(folder).flags |= DENIED;
            }
        }
        self.each_upwards(folder, |n| {
            n.size += size;
            n.files += files;
        });
        more
    }

    fn each_upwards(&mut self, id: u32, change: impl Fn(&mut Node)) {
        let mut at = id;
        while at != NONE {
            let node = self.node_mut(at);
            change(node);
            at = node.parent;
        }
    }

    /// The next folder to read. `path`, a long one, gets the names from the root to it.
    pub fn take(&mut self, path: &mut Vec<u16>) -> Option<Job> {
        while !self.stopped && self.pauses == 0 && self.looked < self.len() {
            let id = self.looked;
            self.looked += 1;
            if self.node(id).flags & TODO != 0 && self.is_there(id) {
                self.node_mut(id).flags &= !TODO;
                self.busy += 1;
                return Some(Job {
                    id,
                    depth: self.names_to(id, path),
                });
            }
        }
        None
    }

    /// The other end of [`Tree::take`].
    pub fn finish(&mut self, id: u32, denied: bool) {
        self.busy -= 1;
        if denied && !self.stopped && self.is_there(id) {
            self.node_mut(id).flags |= DENIED;
            self.denied += 1;
        }
    }

    /// Writes the names from the root on, a separator before each, and says how many.
    fn names_to(&self, id: u32, path: &mut Vec<u16>) -> usize {
        let mut way: Vec<u32> = self.upwards(id).collect();
        // The root is known to who asks.
        way.pop();
        for id in way.iter().rev() {
            path.push(b'\\'.into());
            path.extend(self.name(self.node(*id)));
        }
        way.len()
    }

    fn name(&self, n: &Node) -> impl Iterator<Item = u16> + '_ {
        let text = self.names.at(n.name, n.len);
        let step = if n.flags & WIDE != 0 { 2 } else { 1 };
        text.chunks(step)
            .map(|c| u16::from(c[0]) | c.get(1).map_or(0, |b| u16::from(*b) << 8))
    }

    /// Whether nothing is or will be read.
    pub fn is_done(&self) -> bool {
        self.stopped || (self.busy == 0 && self.looked == self.len())
    }

    pub fn pause(&mut self) {
        self.pauses += 1;
    }

    /// The other end of [`Tree::pause`].
    pub fn go_on(&mut self) {
        self.pauses -= 1;
    }

    /// Whether a folder is being read just now.
    pub fn is_reading(&self) -> bool {
        self.busy > 0
    }

    pub fn stop(&mut self) {
        self.stopped = true;
    }

    /// Folders below the root, and those that could not be read.
    pub fn counts(&self) -> (u64, u64) {
        (self.folders, self.denied)
    }

    pub fn about(&self, id: u32) -> Option<About> {
        self.is_there(id).then(|| self.describe(id))
    }

    fn describe(&self, id: u32) -> About {
        let n = self.node(id);
        let name = char::decode_utf16(self.name(n))
            .map(|c| c.unwrap_or('\u{FFFD}'))
            .collect();
        About {
            flags: n.flags,
            name,
            size: n.size,
            files: n.files.into(),
        }
    }

    pub fn parent(&self, id: u32) -> Option<u32> {
        let parent = self.is_there(id).then(|| self.node(id).parent);
        parent.filter(|p| *p != NONE)
    }

    /// The names from the root to it, a separator before each.
    pub fn path(&self, id: u32) -> Option<Vec<u16>> {
        let mut path = Vec::new();
        if !self.is_there(id) || self.node(id).flags & SMALL != 0 {
            return None;
        }
        self.names_to(id, &mut path);
        Some(path)
    }

    fn cmp_names(&self, a: &Node, b: &Node) -> std::cmp::Ordering {
        if a.flags & WIDE == 0 && b.flags & WIDE == 0 {
            // Each byte is a whole UTF-16 code unit, so the order is the same.
            self.names
                .at(a.name, a.len)
                .cmp(self.names.at(b.name, b.len))
        } else {
            self.name(a).cmp(self.name(b))
        }
    }

    pub fn children(&self, id: u32, most: usize) -> Vec<(u32, About)> {
        if !self.is_there(id) || most == 0 {
            return Vec::new();
        }
        let some = |id: u32| (id != NONE).then_some(id);
        let all = std::iter::successors(some(self.node(id).first), |c| some(self.node(*c).next));
        let mut all: Vec<(Reverse<u64>, u32)> = all
            .filter(|c| self.node(*c).flags & GONE == 0)
            .map(|c| (Reverse(self.node(c).size), c))
            .collect();
        let order = |a: &(Reverse<u64>, u32), b: &(Reverse<u64>, u32)| {
            a.0.cmp(&b.0)
                .then_with(|| self.cmp_names(self.node(a.1), self.node(b.1)))
                .then(a.1.cmp(&b.1))
        };
        // Of a folder with very many only the first have to be in order.
        if most < all.len() {
            all.select_nth_unstable_by(most, order);
            all.truncate(most);
        }
        all.sort_unstable_by(order);
        all.into_iter()
            .map(|(_, c)| (c, self.describe(c)))
            .collect()
    }

    /// Takes it out. The entries below only lose the way to the root, so that this takes no time, and
    /// who still reads there finds that out in [`Tree::put`].
    pub fn remove(&mut self, id: u32) {
        if !self.is_there(id) {
            return;
        }
        let Node {
            size,
            files,
            parent,
            flags,
            ..
        } = *self.node(id);
        if parent == NONE || flags & SMALL != 0 {
            return;
        }
        self.node_mut(id).flags |= GONE;
        self.each_upwards(parent, |n| {
            n.size -= size;
            n.files -= files;
        });
    }
}

const PAGE: usize = 1 << 20;
const LATELY: usize = 1 << 16;

/// The names, one after another, in pages.
struct Names {
    pages: Vec<Vec<u8>>,
    /// Where the last one may begin.
    most: u32,
    /// Where names were put lately, by what is in them: on a drive with programs the same few come
    /// again and again.
    lately: Vec<(u32, u16)>,
}

impl Names {
    fn new() -> Names {
        Names {
            pages: Vec::new(),
            most: u32::MAX,
            lately: vec![(0, 0); LATELY],
        }
    }

    fn at(&self, at: u32, len: u16) -> &[u8] {
        if len == 0 {
            return &[];
        }
        &self.pages[at as usize / PAGE][at as usize % PAGE..][..len.into()]
    }

    fn keep(&mut self, name: &[u8]) -> Option<u32> {
        if name.is_empty() {
            return Some(0);
        }
        let mix = |h: u32, b: &u8| (h ^ u32::from(*b)).wrapping_mul(0x0100_0193);
        let hash = name.iter().fold(0x811C_9DC5, mix);
        let slot = (hash ^ hash >> 16) as usize % LATELY;
        let (at, len) = self.lately[slot];
        if self.at(at, len) == name {
            return Some(at);
        }
        if self
            .pages
            .last()
            .is_none_or(|p| p.len() + name.len() > PAGE)
        {
            self.pages.push(Vec::with_capacity(PAGE));
        }
        let page = self.pages.len() - 1;
        let at = u32::try_from(page * PAGE + self.pages[page].len());
        let at = at.ok().filter(|at| *at <= self.most)?;
        self.pages[page].extend(name);
        self.lately[slot] = (at, name.len() as u16);
        Some(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::found::Found;

    fn wide(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    fn found(folders: &[&str], files: &[(&str, u64)]) -> Found {
        let mut found = Found::default();
        found.begin(true);
        folders
            .iter()
            .for_each(|name| found.folder(&wide(name), 0, true));
        files
            .iter()
            .for_each(|(name, size)| found.file(&wide(name), *size));
        found.finish();
        found
    }

    fn put(tree: &mut Tree, folder: u32, f: Found) {
        tree.put(folder, &f.names, &f.items);
    }

    fn sizes(tree: &Tree, id: u32) -> Vec<(String, u64)> {
        tree.children(id, 9)
            .into_iter()
            .map(|(_, a)| (a.name, a.size))
            .collect()
    }

    fn named(tree: &Tree, folder: u32, name: &str) -> u32 {
        tree.children(folder, 99)
            .into_iter()
            .find(|c| c.1.name == name)
            .unwrap()
            .0
    }

    #[test]
    fn an_entry_is_as_small_as_said() {
        assert_eq!(size_of::<Node>(), 32);
    }

    #[test]
    fn a_folder_there_is_no_room_for_is_said_not_to_be_read() {
        let mut tree = Tree::new();
        tree.take(&mut Vec::new());
        tree.names.most = 0;
        put(&mut tree, 0, found(&["first", "second"], &[("f", 1 << 30)]));
        tree.finish(0, false);
        assert_eq!(tree.counts(), (1, 1));
        let root = tree.about(0).unwrap();
        assert_eq!((root.size, root.is_denied()), (1 << 30, true));
    }

    #[test]
    fn a_folder_taken_out_while_it_is_read_adds_nothing() {
        let mut tree = Tree::new();
        let mut path = Vec::new();
        assert_eq!(tree.take(&mut path), Some(Job { id: 0, depth: 0 }));
        put(&mut tree, 0, found(&["a", "\u{4E2D}"], &[("f", 7)]));
        tree.finish(0, false);
        let a = tree.take(&mut path).unwrap();
        assert_eq!(
            (a.depth, String::from_utf16(&path).unwrap().as_str()),
            (1, r"\a")
        );
        put(&mut tree, a.id, found(&["deep"], &[("g", 100)]));
        tree.finish(a.id, false);
        path.clear();
        let other = tree.take(&mut path).unwrap();
        assert_eq!(String::from_utf16(&path).unwrap(), "\\\u{4E2D}");
        let deep = tree.take(&mut path).unwrap();

        put(&mut tree, deep.id, found(&["more"], &[("h", 1000)]));
        assert_eq!(tree.about(0).map(|r| (r.size, r.files)), Some((1107, 3)));
        tree.remove(a.id);
        assert_eq!(tree.about(0).map(|r| (r.size, r.files)), Some((7, 1)));
        // Both threads go on for a moment.
        put(&mut tree, deep.id, found(&["late"], &[("i", 5000)]));
        tree.finish(deep.id, true);
        put(&mut tree, other.id, found(&[], &[("j", 1)]));
        tree.finish(other.id, false);
        assert_eq!(tree.about(0).map(|r| (r.size, r.files)), Some((8, 2)));
        assert_eq!(tree.counts().1, 0);

        // "more" is not read any more, and nothing below is known.
        assert_eq!(tree.take(&mut path), None);
        assert!(tree.is_done());
        assert!(tree.about(deep.id).is_none() && tree.path(deep.id).is_none());
        assert!(tree.children(a.id, 9).is_empty() && tree.parent(deep.id).is_none());
        // Once more, and what is below, changes nothing.
        tree.remove(a.id);
        tree.remove(deep.id);
        tree.remove(0);
        tree.remove(12345);
        assert_eq!(sizes(&tree, 0), [("f".into(), 7), ("\u{4E2D}".into(), 1)]);
    }

    #[test]
    fn the_largest_first_and_the_same_by_name() {
        let mut tree = Tree::new();
        tree.take(&mut Vec::new());
        put(
            &mut tree,
            0,
            found(&["z", "empty"], &[("b", 5), ("c", 9), ("a", 5)]),
        );
        let names = |most| {
            tree.children(0, most)
                .into_iter()
                .map(|c| c.1.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(9), ["c", "a", "b", "empty", "z"]);
        assert_eq!(names(2), ["c", "a"]);
        assert_eq!(names(0), [""; 0]);
        assert_eq!(tree.parent(named(&tree, 0, "b")), Some(0));
    }

    #[test]
    fn tied_children_keep_utf16_then_id_order_at_every_cutoff() {
        let mut tree = Tree::new();
        let mut f = Found::default();
        f.begin(false);
        for name in ["aÿ", "aĀ", "a", "aé", "a😀", "a\u{e000}", "aé", "gone"] {
            f.folder(&wide(name), 0, true);
        }
        f.file(&wide("x"), 0);
        f.file(&wide("y"), 0);
        f.finish();
        put(&mut tree, 0, f);
        tree.remove(named(&tree, 0, "gone"));

        // The small files have an empty name. The surrogate pair sorts before U+E000.
        let expected = [
            (9, ""),
            (3, "a"),
            (4, "aé"),
            (7, "aé"),
            (1, "aÿ"),
            (2, "aĀ"),
            (5, "a😀"),
            (6, "a\u{e000}"),
        ];
        for most in 0..=expected.len() + 1 {
            let children = tree.children(0, most);
            let actual = children.iter().map(|(id, a)| (*id, a.name.as_str()));
            assert!(
                actual.eq(expected.iter().copied().take(most)),
                "most={most}"
            );
        }
    }

    #[test]
    fn the_rest_has_a_number_and_no_path() {
        let mut tree = Tree::new();
        tree.take(&mut Vec::new());
        let mut f = Found::default();
        f.begin(false);
        (0..5).for_each(|n| f.file(&wide("x"), n));
        f.finish();
        put(&mut tree, 0, f);
        let (id, small) = tree.children(0, 9).pop().unwrap();
        assert_eq!((small.flags, small.size, small.files), (SMALL, 10, 5));
        assert!(tree.path(id).is_none());
        tree.remove(id);
        assert_eq!(tree.about(0).unwrap().size, 10);
    }

    #[test]
    fn nothing_changes_after_the_stop() {
        let mut tree = Tree::new();
        tree.take(&mut Vec::new());
        tree.stop();
        put(&mut tree, 0, found(&["a"], &[("b", 5)]));
        tree.finish(0, true);
        assert!(tree.is_done() && sizes(&tree, 0).is_empty());
        assert_eq!((tree.counts(), tree.take(&mut Vec::new())), ((0, 0), None));
    }

    #[test]
    fn many_entries_and_names_keep_their_places() {
        let mut tree = Tree::new();
        tree.take(&mut Vec::new());
        let mut f = Found::default();
        f.begin(true);
        let name = |n: u32| format!("{n:06}{}", "\u{4E2D}".repeat(n as usize % 60));
        (0..50_000).for_each(|n| f.folder(&wide(&name(n)), 0, true));
        f.finish();
        put(&mut tree, 0, f);
        // By name, as all are as large.
        let all = tree.children(0, usize::MAX);
        assert_eq!(all.len(), 50_000);
        assert!(all.iter().zip(0..).all(|(c, n)| c.1.name == name(n)));
    }
}

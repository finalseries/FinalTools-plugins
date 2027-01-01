//! The files and folders of an archive, one in the other. Only what is in the folders that were opened is made: an archive
//! may have a hundred thousand names, and each of them many folders that nothing else is said of.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::ops::Range;
use std::sync::Arc;

use lang::tr;

use crate::list::{Item, Kind, Name, Record, Records};
use crate::names::Reading;
use crate::order::Keys;

/// So many folders are in each other. What is deeper is in the last of them, with the rest of its path.
pub(crate) const DEEP: usize = 64;
/// Longer names are not seen whole.
pub(crate) const LETTERS: usize = 4_096;
/// So much of their end is.
pub(crate) const LAST: usize = 32;

/// All that was read of an archive, as it came. Of each item only where it is there is kept.
#[derive(Default)]
pub(crate) struct Items {
    parts: Vec<Arc<[u8]>>,
    at: Vec<(u32, u32)>,
}

impl Items {
    pub fn len(&self) -> usize {
        self.at.len()
    }

    /// How many parts there are.
    pub fn parts(&self) -> usize {
        self.parts.len()
    }

    /// `other` is given what is no item.
    pub fn add(
        &mut self,
        part: &Arc<[u8]>,
        mut other: impl FnMut(Record),
        mut one: impl FnMut(&Item),
    ) {
        let mut records = Records::of(part);
        loop {
            let at = (part.len() - records.left()) as u32;
            match records.next() {
                None => break,
                Some(Record::Item(item)) => {
                    self.at.push((self.parts.len() as u32, at));
                    one(&item);
                }
                Some(record) => other(record),
            }
        }
        self.parts.push(part.clone());
    }

    pub fn get(&self, n: u32) -> Item<'_> {
        let (part, at) = self.at[n as usize];
        match Records::of(&self.parts[part as usize][at as usize..]).next() {
            Some(Record::Item(item)) => item,
            // There was one.
            _ => unreachable!(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What {
    /// One without anything in it, whatever it is.
    One,
    Folder,
    /// Where all are whose names lead elsewhere.
    Odd,
}

/// One that has a row of its own as long as all it is in is open.
#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub what: What,
    /// The one it is, or for a folder nothing else is said of, one that is in it.
    pub item: u32,
    pub is_own: bool,
    /// From 0.
    pub deep: u8,
    /// Another one has the same name.
    pub again: bool,
    pub open: bool,
    /// The first level is in none.
    pub parent: Option<u32>,
    /// What is in it, in [`Tree::order`].
    all: Range<u32>,
    inside: Option<Range<u32>>,
    /// Of what it is called.
    hash: u64,
}

/// Which node it was, whatever its name is read as now. How deep it is may be another thing then: in some encodings a letter
/// has a `\` in it that is one of its own in others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    item: u32,
    /// How many bytes of the item's name are that of the folder, or all of them. None for the one of the odd.
    end: Option<u32>,
}

const ALL: Option<u32> = Some(u32::MAX);

/// How much there is of all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sum {
    pub files: u64,
    pub folders: u64,
    pub links: u64,
    pub others: u64,
    /// None if no number is that large.
    pub size: Option<u64>,
    /// Of so many the size is not known.
    pub unknown: u64,
    pub locked: bool,
    /// Some of a name means nothing in this encoding.
    pub broken: bool,
}

#[derive(Default)]
pub(crate) struct Tree {
    nodes: Vec<Node>,
    /// The items in the order of the folders they are in, as far as that is known.
    order: Vec<u32>,
    first: Range<u32>,
    /// Those that are seen, from the first on.
    pub rows: Vec<u32>,
    hash: RandomState,
}

impl Tree {
    /// All folders are closed.
    pub fn new(items: &Items, reading: &Reading) -> Tree {
        let (mut odd, mut rest) = (Vec::new(), Vec::new());
        let which = each(items.len(), |n| {
            let item = items.get(n as u32);
            let is_odd = reading.is_odd(&item.name);
            (is_odd, !is_odd && is_root(reading, &item))
        });
        for (n, (is_odd, is_root)) in (0..).zip(which) {
            if is_odd {
                odd.push(n);
            } else if !is_root {
                rest.push(n);
            }
        }
        let count = odd.len() as u32;
        odd.append(&mut rest);
        let mut tree = Tree {
            order: odd,
            ..Tree::default()
        };
        let all = count..tree.order.len() as u32;
        let head = (count > 0).then(|| Node {
            what: What::Odd,
            item: tree.order[0],
            is_own: false,
            deep: 0,
            again: false,
            open: false,
            parent: None,
            all: 0..count,
            inside: None,
            hash: 0,
        });
        let is_odd = head.is_some();
        tree.nodes.extend(head);
        tree.first = tree.grow(items, reading, all, 0, None);
        tree.first.start -= u32::from(is_odd);
        tree.list();
        tree
    }

    pub fn node(&self, n: u32) -> &Node {
        &self.nodes[n as usize]
    }

    /// What is in there, as nodes of their own in the order they are seen. All of `all` are in the same folder, `deep` folders
    /// deep.
    fn grow(
        &mut self,
        items: &Items,
        reading: &Reading,
        all: Range<u32>,
        deep: u8,
        parent: Option<u32>,
    ) -> Range<u32> {
        let from = self.nodes.len() as u32;
        let here = &self.order[all.start as usize..all.end as usize];
        if let Some(text) = common_folder(items, reading, here, deep) {
            // All are already together, in the order they would be put in this folder.
            self.nodes.push(Node {
                what: What::Folder,
                item: here[0],
                is_own: false,
                deep,
                again: false,
                open: false,
                parent,
                all,
                inside: None,
                hash: self.hash_of(&text),
            });
            return from..from + 1;
        }

        // For each name which one it is, how many there are of it, and whether one is a folder.
        #[derive(Clone, Copy)]
        struct Same {
            folder: Option<u32>,
            count: u32,
        }
        let mut names: HashMap<u64, Same> = HashMap::new();
        let key = Keys::new(all.len());
        let mut keys = Vec::new();
        let mut new: Vec<Node> = Vec::new();
        // Which folder each that is deeper is in.
        let mut inner: Vec<(u32, u32)> = Vec::new();
        let known = each(here.len(), |at| {
            let item = items.get(here[at]);
            let at = locate(reading, &item, deep)?;
            let text = reading.text(&item.name.bytes[at.step.clone()], item.name.sure);
            // Of those that are in the same folder only one needs it.
            let key = (!at.is_inner).then(|| key.of(&text));
            let whole = reading.hash(&item.name, false).filter(|_| !at.is_inner);
            Some((whole.unwrap_or_else(|| self.hash_of(&text)), key, at))
        });
        for (n, known) in here.iter().copied().zip(known) {
            let Some((hash, made, at)) = known else {
                continue;
            };
            let same = names.entry(hash).or_insert(Same {
                folder: None,
                count: 0,
            });
            // More than one that says it is this folder are all seen.
            let folder = same
                .folder
                .filter(|f| at.is_inner || !new[*f as usize].is_own);
            if let (true, Some(folder)) = (at.is_folder, folder) {
                if at.is_inner {
                    inner.push((folder, n));
                } else {
                    let node = &mut new[folder as usize];
                    (node.item, node.is_own) = (n, true);
                }
                continue;
            }
            same.count += 1;
            let is_first = at.is_folder && same.folder.is_none();
            let number = new.len() as u32;
            if is_first {
                same.folder = Some(number);
            }
            if at.is_inner {
                inner.push((number, n));
            }
            keys.push(made.unwrap_or_else(|| {
                let name = items.get(n).name;
                key.of(&reading.text(&name.bytes[at.step.clone()], name.sure))
            }));
            new.push(Node {
                what: if is_first { What::Folder } else { What::One },
                item: n,
                is_own: !at.is_inner,
                deep,
                again: false,
                open: false,
                parent,
                all: 0..0,
                inside: None,
                hash,
            });
        }
        // Those that are in the same folder come together: each has its room by how many there are.
        let mut ends = vec![0; new.len()];
        inner
            .iter()
            .for_each(|(folder, _)| ends[*folder as usize] += 1);
        let mut next = all.start;
        for (node, end) in new.iter_mut().zip(&mut ends) {
            node.all = next..next + *end;
            next += *end;
            *end = node.all.start;
        }
        for (folder, n) in inner {
            let at = &mut ends[folder as usize];
            self.order[*at as usize] = n;
            *at += 1;
        }
        // Folders first. What differs only in how large its letters are has an order as well.
        let of = |(node, key): (&Node, Box<[u8]>)| {
            let item = items.get(node.item);
            let is_folder = node.what == What::Folder || reading.is_folder(&item.name, item.kind);
            (
                !is_folder,
                key,
                item.name.bytes,
                item.name.end.map(|end| end.bytes),
            )
        };
        let ranks: Vec<_> = new.iter().zip(keys).map(of).collect();
        let mut sorted: Vec<u32> = (0..new.len() as u32).collect();
        sorted.sort_by(|a, b| ranks[*a as usize].cmp(&ranks[*b as usize]));
        for n in sorted {
            let node = &new[n as usize];
            self.nodes.push(Node {
                again: names[&node.hash].count > 1,
                ..node.clone()
            });
        }
        from..self.nodes.len() as u32
    }

    fn grow_odd(&mut self, items: &Items, reading: &Reading, parent: u32) -> Range<u32> {
        let from = self.nodes.len() as u32;
        let all = self.nodes[parent as usize].all.clone();
        let mut names: HashMap<u64, u32> = HashMap::new();
        let key = Keys::new(all.len());
        let known = each(all.len(), |at| {
            let name = items.get(self.order[all.start as usize + at]).name;
            let text = reading.text(name.bytes, name.sure);
            let hash = reading
                .hash(&name, true)
                .unwrap_or_else(|| self.hash_of(&text));
            (hash, key.of(&text))
        });
        for (hash, _) in &known {
            *names.entry(*hash).or_default() += 1;
        }
        let mut sorted: Vec<usize> = (0..all.len()).collect();
        sorted.sort_by(|a, b| known[*a].1.cmp(&known[*b].1));
        for n in sorted {
            self.nodes.push(Node {
                what: What::One,
                item: self.order[all.start as usize + n],
                is_own: true,
                deep: 1,
                again: names[&known[n].0] > 1,
                open: false,
                parent: Some(parent),
                all: 0..0,
                inside: None,
                hash: known[n].0,
            });
        }
        from..self.nodes.len() as u32
    }

    fn hash_of(&self, text: &str) -> u64 {
        hash_of(&self.hash, 0, text)
    }

    /// Whether it is one that can be opened. [`Tree::list`] is to be called then.
    fn open(&mut self, items: &Items, reading: &Reading, n: u32) -> bool {
        let node = self.node(n).clone();
        if node.what == What::One {
            return false;
        }
        if node.inside.is_none() {
            let inside = if node.what == What::Odd {
                self.grow_odd(items, reading, n)
            } else {
                self.grow(items, reading, node.all, node.deep + 1, Some(n))
            };
            self.nodes[n as usize].inside = Some(inside);
        }
        self.nodes[n as usize].open = true;
        true
    }

    /// Opens it, or closes it.
    pub fn turn(&mut self, items: &Items, reading: &Reading, n: u32) {
        if self.node(n).open {
            self.nodes[n as usize].open = false;
        } else {
            self.open(items, reading, n);
        }
        self.list();
    }

    /// How many are right in it, if it is open.
    pub fn inside(&self, n: u32) -> usize {
        self.node(n).inside.as_ref().map_or(0, |all| all.len())
    }

    fn list(&mut self) {
        self.rows.clear();
        let mut left = vec![self.first.clone()];
        while let Some(mut all) = left.pop() {
            while let Some(n) = all.next() {
                self.rows.push(n);
                let node = &self.nodes[n as usize];
                if let Some(inside) = node.inside.as_ref().filter(|_| node.open) {
                    left.push(all);
                    all = inside.clone();
                }
            }
        }
    }

    pub fn place(&self, items: &Items, reading: &Reading, n: u32) -> Place {
        let node = self.node(n);
        let end = match node.what {
            What::Odd => None,
            _ if node.is_own => ALL,
            _ => locate(reading, &items.get(node.item), node.deep).map(|at| at.step.end as u32),
        };
        let item = node.item;
        Place { item, end }
    }

    /// All that are open, and the closed ones they are in, each before those that are in it.
    pub fn opened(&self, items: &Items, reading: &Reading) -> Vec<(Place, bool)> {
        let mut all = Vec::new();
        let mut needed = vec![false; self.nodes.len()];
        for (n, node) in self.nodes.iter().enumerate().rev() {
            if node.open || needed[n] {
                all.push((self.place(items, reading, n as u32), node.open));
                if let Some(parent) = node.parent {
                    needed[parent as usize] = true;
                }
            }
        }
        all.reverse();
        all
    }

    /// Opens what was open before, though more came since, or the names are read in another way.
    pub fn open_all(&mut self, items: &Items, reading: &Reading, places: &[(Place, bool)]) {
        for (place, open) in places {
            // What is odd only now is in no folder that was open.
            if place.end.is_some() && reading.is_odd(&items.get(place.item).name) {
                continue;
            }
            if let Some(n) = self.make(items, reading, *place) {
                self.open(items, reading, n);
                self.nodes[n as usize].open &= open;
            }
        }
        self.list();
    }

    /// Opens all that one is in.
    pub fn reveal(&mut self, items: &Items, reading: &Reading, place: Place) {
        let mut inner = self.make(items, reading, place);
        // Names that were in other folders may be in one now that is there already, and closed.
        while let Some(parent) = inner.and_then(|n| self.node(n).parent) {
            self.nodes[parent as usize].open = true;
            inner = Some(parent);
        }
        self.list();
    }

    /// That one, with all it is in. What is made for it is open: nobody closed it.
    fn make(&mut self, items: &Items, reading: &Reading, place: Place) -> Option<u32> {
        loop {
            let (n, is_it) = self.find(items, reading, place)?;
            if is_it {
                return Some(n);
            }
            if self.node(n).inside.is_some() || !self.open(items, reading, n) {
                return None;
            }
        }
    }

    /// That one, and true. If it is not made, the deepest folder it is in that is.
    fn find(&self, items: &Items, reading: &Reading, place: Place) -> Option<(u32, bool)> {
        let item = items.get(place.item);
        let own = |n: &u32| self.node(*n).is_own && self.node(*n).item == place.item;
        let Some(end) = place.end.filter(|_| !reading.is_odd(&item.name)) else {
            let head = Some(self.first.start).filter(|n| self.first.contains(n));
            let head = head.filter(|n| self.node(*n).what == What::Odd)?;
            if place.end.is_none() {
                return Some((head, true));
            }
            let one = self
                .node(head)
                .inside
                .clone()
                .and_then(|mut all| all.find(own));
            return Some(one.map_or((head, false), |one| (one, true)));
        };
        let mut found = None;
        let mut all = self.first.clone();
        let way = way(reading, &item, end as usize);
        for (level, at) in way.iter().enumerate() {
            let one = if at.is_inner {
                let text = reading.text(&item.name.bytes[at.step.clone()], item.name.sure);
                let hash = self.hash_of(&text);
                all.clone().find(|n| {
                    let node = self.node(*n);
                    node.what == What::Folder && node.hash == hash
                })
            } else {
                all.clone().find(own)
            };
            let Some(n) = one else {
                break;
            };
            found = Some((n, level + 1 == way.len()));
            let Some(inside) = self.node(n).inside.clone() else {
                break;
            };
            all = inside;
        }
        found
    }

    /// The row it has now, or that of the first closed folder it is in.
    pub fn row(&self, items: &Items, reading: &Reading, place: Place) -> Option<usize> {
        let (mut n, _) = self.find(items, reading, place)?;
        let mut at = n;
        while let Some(parent) = self.node(at).parent {
            if !self.node(parent).open {
                n = parent;
            }
            at = parent;
        }
        self.rows.iter().position(|row| *row == n)
    }

    /// What is seen of it as its name.
    pub fn label(&self, items: &Items, reading: &Reading, n: u32) -> String {
        let node = self.node(n);
        let item = items.get(node.item);
        let name = &item.name;
        if node.what == What::Odd {
            return tr!("名称异常的项目", "Items with unusual names").into();
        }
        let is_odd = node.parent.is_some_and(|p| self.node(p).what == What::Odd);
        let step = match locate(reading, &item, node.deep) {
            Some(at) if !is_odd => at.step,
            _ => 0..name.bytes.len(),
        };
        let is_last = node.is_own;
        let text = reading.text(&name.bytes[step], name.sure);
        match name.end.filter(|_| is_last) {
            Some(end) => format!("{text}…{}", reading.last(&end, name.sure, LAST)),
            None => named(text).into_owned(),
        }
    }

    /// The whole of its name with all it is in, and its last letters if there are more than are to be seen.
    pub fn path(&self, items: &Items, reading: &Reading, n: u32) -> (String, Option<String>) {
        let node = self.node(n);
        let item = items.get(node.item);
        let name = &item.name;
        let end = match locate(reading, &item, node.deep) {
            Some(at) if !node.is_own => at.step.end,
            _ => name.bytes.len(),
        };
        let text = reading.text(&name.bytes[..end], name.sure);
        shorten(reading, name, text, node.is_own)
    }
}

/// Goes through all of them, and all their folders.
pub(crate) fn sum(items: &Items, reading: &Reading) -> Sum {
    let hash_by = RandomState::new();
    let mut sum = Sum {
        size: Some(0),
        ..Sum::default()
    };
    // Where each goes on that is in more folders, and the ones it is in.
    let mut left: Vec<(u32, u32, u64)> = Vec::new();
    let mut last_parent = None;
    for n in 0..items.len() as u32 {
        let item = items.get(n);
        let is_folder = reading.is_folder(&item.name, item.kind);
        match item.kind {
            _ if is_folder => {}
            Kind::Link => sum.links += 1,
            Kind::Special => sum.others += 1,
            Kind::File | Kind::Folder => sum.files += 1,
        }
        sum.locked |= item.locked;
        if !is_folder {
            match item.size {
                Some(size) => sum.size = sum.size.and_then(|all| all.checked_add(size)),
                // Of a link there is nothing to be unpacked.
                None => sum.unknown += u64::from(item.kind == Kind::File),
            }
        }
        let name = &item.name;
        if reading.is_odd(name) {
            sum.folders += u64::from(is_folder);
            sum.broken |= is_broken(reading, name, 0..name.bytes.len());
            continue;
        }
        // Only implicit folders remain for these files. Neither slash can be part of
        // a letter, and reading the name cannot set broken.
        if item.kind == Kind::File
            && !is_folder
            && name.end.is_none()
            && (name.sure || name.bytes.is_ascii())
        {
            let Some(at) = name.bytes.iter().rposition(|b| matches!(b, b'/' | b'\\')) else {
                continue;
            };
            let (parent, leaf) = name.bytes.split_at(at + 1);
            // A trailing dot is ignored by step, so it need not put anything in this parent.
            if leaf != b"." {
                if last_parent == Some(parent) {
                    continue;
                }
                last_parent = Some(parent);
            }
        } else if reading.step(name, 0).is_none() {
            sum.folders += u64::from(is_folder && !is_root(reading, &item));
            continue;
        }
        left.push((n, 0, 0));
    }
    // Folder by folder, so that no more than one for each item is remembered at a time.
    let (mut all, mut own) = (HashSet::new(), HashSet::new());
    for level in 0..DEEP {
        all.clear();
        own.clear();
        let steps = each(left.len(), |at| {
            let (n, from, before) = left[at];
            let item = items.get(n);
            let name = &item.name;
            let (step, next) = reading.step(name, from as usize)?;
            let is_last = reading.step(name, next).is_none();
            let is_folder = !is_last || reading.is_folder(name, item.kind);
            // The last level has the rest of the path in it.
            let is_rest = level == DEEP - 1 && !is_last;
            let end = if is_rest { name.bytes.len() } else { step.end };
            let text = reading.text(&name.bytes[step.start..end], name.sure);
            let mut found = Step {
                is_broken: !name.sure && text.contains('\u{FFFD}'),
                more: 0,
                folder: None,
                next: None,
            };
            if is_rest {
                found.more = u64::from(reading.is_folder(name, item.kind));
            } else if is_folder {
                let hash = hash_of(&hash_by, before, &text);
                found.folder = Some((hash, is_last));
                found.next = (!is_last).then_some((n, next as u32, hash));
            }
            Some(found)
        });
        left.clear();
        for found in steps.into_iter().flatten() {
            sum.broken |= found.is_broken;
            sum.folders += found.more;
            if let Some((hash, is_own)) = found.folder {
                all.insert(hash);
                // Each that says it is that folder is there.
                sum.folders += u64::from(is_own && !own.insert(hash));
            }
            left.extend(found.next);
        }
        sum.folders += all.len() as u64;
        if left.is_empty() {
            break;
        }
    }
    sum
}

fn hash_of(by: &RandomState, before: u64, text: &str) -> u64 {
    let mut hash = by.build_hasher();
    hash.write_u64(before);
    hash.write(text.as_bytes());
    hash.finish()
}

/// What one step of a path adds to a [`Sum`].
struct Step {
    is_broken: bool,
    /// Folders that are in no other one's count.
    more: u64,
    /// By its path, and whether the item is that folder itself.
    folder: Option<(u64, bool)>,
    next: Option<(u32, u32, u64)>,
}

/// What comes of each number, in order. Of many, several threads do it, for the person waits for it.
fn each<T: Send>(count: usize, what: impl Fn(usize) -> T + Sync) -> Vec<T> {
    const FEW: usize = 4_096;
    const THREADS: usize = 8;
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let threads = threads.min(THREADS).min(count.div_ceil(FEW));
    if threads <= 1 {
        return (0..count).map(what).collect();
    }
    let (part, what) = (count.div_ceil(threads), &what);
    let some = |from: usize| {
        (from..(from + part).min(count))
            .map(what)
            .collect::<Vec<T>>()
    };
    std::thread::scope(|scope| {
        let started: Vec<_> = (1..threads)
            .map(|n| scope.spawn(move || some(n * part)))
            .collect();
        let mut all = some(0);
        for thread in started {
            match thread.join() {
                Ok(more) => all.extend(more),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        all
    })
}

impl Items {
    pub fn is_folder(&self, reading: &Reading, n: u32) -> bool {
        let item = self.get(n);
        reading.is_folder(&item.name, item.kind)
    }
}

fn is_broken(reading: &Reading, name: &Name, part: Range<usize>) -> bool {
    !name.sure && reading.text(&name.bytes[part], false).contains('\u{FFFD}')
}

/// The folder all of it is in, which a TAR may have by the name of `./`: there is no row for that.
fn is_root(reading: &Reading, item: &Item) -> bool {
    !item.name.bytes.is_empty()
        && reading.is_folder(&item.name, item.kind)
        && reading.step(&item.name, 0).is_none()
}

/// One with nothing that can be seen in its name says so.
pub(crate) fn named(text: Cow<'_, str>) -> Cow<'_, str> {
    if text.trim().is_empty() {
        tr!("（没有名称）", "(No name)").into()
    } else {
        text
    }
}

/// As much of a name as is seen, and its end if that is not all.
pub(crate) fn shorten(
    reading: &Reading,
    name: &Name,
    text: Cow<str>,
    is_whole: bool,
) -> (String, Option<String>) {
    let end = name.end.filter(|_| is_whole);
    let cut = text.char_indices().nth(LETTERS).map(|(at, _)| at);
    let last = match end {
        Some(end) => Some(reading.last(&end, name.sure, LAST)),
        None => cut.map(|_| {
            let from = text
                .char_indices()
                .nth_back(LAST - 1)
                .map_or(0, |(at, _)| at);
            text[from..].to_owned()
        }),
    };
    let shown = &text[..cut.unwrap_or(text.len())];
    (named(shown.into()).into_owned(), last)
}

/// What an item has to do with a folder it is in, `deep` folders deep.
struct At {
    /// What it is called there.
    step: Range<usize>,
    /// It is in a folder there, or is one.
    is_folder: bool,
    /// It is in that, and not that itself.
    is_inner: bool,
}

/// A single implicit folder. Only try this when opening a large folder, so a
/// late mismatch never adds a pass over the archive on initial display.
fn common_folder<'a>(
    items: &'a Items,
    reading: &Reading,
    here: &[u32],
    deep: u8,
) -> Option<Cow<'a, str>> {
    if deep == 0 || here.len() < 32 {
        return None;
    }
    let first = items.get(here[0]);
    let at = locate(reading, &first, deep)?;
    if !at.is_inner || first.name.end.is_some() {
        return None;
    }
    // With the same encoding and bytes through the separator, even a backslash
    // within a letter is read the same way. Require another step after it.
    let prefix = &first.name.bytes[..=at.step.end];
    let fits = |&n: &u32| {
        let name = items.get(n).name;
        name.sure == first.name.sure
            && name.end.is_none()
            && name.bytes.starts_with(prefix)
            && name
                .bytes
                .get(prefix.len())
                .is_some_and(|b| !matches!(b, b'.' | b'/' | b'\\'))
    };
    // Check every name, working from both ends to catch a different group early.
    let mut rest = here[1..].iter();
    while let Some(n) = rest.next() {
        if !fits(n) || rest.next_back().is_some_and(|n| !fits(n)) {
            return None;
        }
    }
    Some(reading.text(&first.name.bytes[at.step], first.name.sure))
}

/// None if it is the folder itself.
fn locate(reading: &Reading, item: &Item, deep: u8) -> Option<At> {
    let name = &item.name;
    let mut from = 0;
    for _ in 0..deep {
        from = reading.step(name, from)?.1;
    }
    locate_from(reading, item, deep, from).map(|(at, _)| at)
}

/// The same for who knows where its name goes on there. Gives as well where it does behind that.
fn locate_from(reading: &Reading, item: &Item, deep: u8, from: usize) -> Option<(At, usize)> {
    let name = &item.name;
    let all = name.bytes.len();
    let whole = |step| At {
        step,
        is_folder: false,
        is_inner: false,
    };
    let Some((step, next)) = reading.step(name, from) else {
        // Without any name, or one that says nothing.
        return (deep == 0).then(|| (whole(0..all), all));
    };
    let is_last = reading.step(name, next).is_none();
    if usize::from(deep) == DEEP - 1 && !is_last {
        return Some((whole(step.start..all), all));
    }
    let at = At {
        step,
        is_folder: !is_last || reading.is_folder(name, item.kind),
        is_inner: !is_last,
    };
    Some((at, next))
}

/// All an item is in, one in the other, and then itself. Of a folder that ends there in its name, only up to that.
fn way(reading: &Reading, item: &Item, end: usize) -> Vec<At> {
    let (mut all, mut from) = (Vec::new(), 0);
    for deep in 0..DEEP as u8 {
        let Some((at, next)) = locate_from(reading, item, deep, from) else {
            break;
        };
        if deep > 0 && at.step.start >= end {
            break;
        }
        from = next;
        let is_inner = at.is_inner;
        all.push(at);
        if !is_inner {
            break;
        }
    }
    all
}

#[cfg(test)]
pub(crate) mod tests {
    use preview_text::encoding::Encoding;

    use super::*;
    use crate::list::write;
    use crate::names::Code;

    pub fn item(name: &[u8]) -> Item<'_> {
        let kind = if name.ends_with(b"/") {
            Kind::Folder
        } else {
            Kind::File
        };
        Item {
            name: Name::new(name, false),
            kind,
            size: Some(1),
            rough: false,
            packed: crate::list::Packed::Is(1),
            time: None,
            locked: false,
            target: None,
        }
    }

    pub fn part(items: &[Item]) -> Arc<[u8]> {
        let mut part = Vec::new();
        for item in items {
            write(&Record::Item(*item), &mut part);
        }
        part.into()
    }

    struct All {
        items: Items,
        reading: Reading,
        tree: Tree,
    }

    impl All {
        fn of(names: &[&[u8]]) -> All {
            let mut items = Items::default();
            let all: Vec<_> = names.iter().map(|name| item(name)).collect();
            items.add(&part(&all), |_| (), |_| ());
            let reading = Reading::new(Encoding::BIG5, Some(Code::UTF_8));
            let tree = Tree::new(&items, &reading);
            All {
                items,
                reading,
                tree,
            }
        }

        /// The names in the rows, each as far in as its folder, with `*` behind one that is there twice.
        fn seen(&self) -> Vec<String> {
            let row = |n: &u32| {
                let node = self.tree.node(*n);
                let label = self.tree.label(&self.items, &self.reading, *n);
                let end = match node.what {
                    What::One => "",
                    _ if node.open => "-",
                    _ => "+",
                };
                let again = if node.again { "*" } else { "" };
                format!("{}{label}{end}{again}", " ".repeat(node.deep.into()))
            };
            self.tree.rows.iter().map(row).collect()
        }

        fn turn(&mut self, row: usize) {
            let n = self.tree.rows[row];
            self.tree.turn(&self.items, &self.reading, n);
        }

        fn open_everything(&mut self) {
            let mut row = 0;
            while let Some(n) = self.tree.rows.get(row) {
                if !self.tree.node(*n).open {
                    self.turn(row);
                }
                row += 1;
            }
        }
    }

    impl All {
        /// One of the rows is still that item when the names are read in another way, and when they are as before again.
        fn is_kept_in_others(&self, any: usize, what: &str) {
            let own = |row: &&u32| self.tree.node(**row).is_own;
            let own: Vec<&u32> = self.tree.rows.iter().filter(own).collect();
            if own.is_empty() {
                return;
            }
            let n = *own[any % own.len()];
            let item = self.tree.node(n).item;
            let place = self.tree.place(&self.items, &self.reading, n);
            let opened = self.tree.opened(&self.items, &self.reading);
            for code in [Code::UTF_8, Code::Of(Encoding::BIG5), Code::Ibm437] {
                let other = Reading::new(Encoding::BIG5, Some(code));
                if is_root(&other, &self.items.get(item)) {
                    continue;
                }
                let made = |reading: &Reading, place, opened: &[_]| {
                    let mut tree = Tree::new(&self.items, reading);
                    tree.open_all(&self.items, reading, opened);
                    tree.reveal(&self.items, reading, place);
                    let row = tree.row(&self.items, reading, place).unwrap();
                    let node = tree.node(tree.rows[row]);
                    assert!(node.is_own && node.item == item, "{code:?} {item} {what}");
                    let opened = tree.opened(&self.items, reading);
                    (tree.place(&self.items, reading, tree.rows[row]), opened)
                };
                let (place, opened) = made(&other, place, &opened);
                made(&self.reading, place, &opened);
            }
        }
    }

    #[test]
    fn a_shared_path_keeps_every_item_and_opens_as_before() {
        let mut all = All::of(&[&b"a/b/file"[..]; 40]);
        all.open_everything();
        let seen = all.seen();
        assert_eq!(seen[..2], ["a-", " b-"]);
        assert_eq!(seen[2..], ["  file*"; 40]);
        for (i, &n) in all.tree.rows[2..].iter().enumerate() {
            assert_eq!(all.tree.node(n).item, i as u32);
        }
        all.is_kept_in_others(17, "a/b/file");
    }

    #[test]
    fn one_name_among_many_can_change_the_folder() {
        let mut names = [&b"a/b/file"[..]; 40];
        names[38] = b"a/c/file";
        let mut all = All::of(&names);
        all.turn(0);
        assert_eq!(all.seen(), ["a-", " b+", " c+"]);

        for name in [&b"a/b/"[..], b"a/b//", b"a/b/./"] {
            names[17] = name;
            names[38] = b"a/b/file";
            let mut all = All::of(&names);
            all.turn(0);
            assert_eq!(all.seen(), ["a-", " b+"]);
            let b = all.tree.node(all.tree.rows[1]);
            assert!(b.is_own && b.item == 17);
        }
    }

    #[test]
    fn a_backslash_in_a_shared_prefix_can_belong_to_a_letter() {
        let mut group = [item(b"a/\xA5\\d/file"); 40];
        group[17].name.sure = true;
        let mut items = Items::default();
        items.add(&part(&group), |_| (), |_| ());
        let reading = Reading::new(Encoding::BIG5, Some(Code::Of(Encoding::BIG5)));
        let mut tree = Tree::new(&items, &reading);
        tree.turn(&items, &reading, tree.rows[0]);
        assert_eq!(tree.rows.len(), 3);
    }

    #[test]
    fn folders_come_first_and_are_closed() {
        let mut all = All::of(&[
            b"b10.txt",
            b"b2.txt",
            b"z/in/deep.txt",
            b"a/",
            b"z/x.txt",
            b"./c//d.txt",
            b"./",
        ]);
        assert_eq!(all.seen(), ["a+", "c+", "z+", "b2.txt", "b10.txt"]);
        all.turn(2);
        let open = ["a+", "c+", "z-", " in+", " x.txt", "b2.txt", "b10.txt"];
        assert_eq!(all.seen(), open);
        all.turn(3);
        assert_eq!(all.seen()[3..6], [" in-", "  deep.txt", " x.txt"]);
        // One that is closed with an open one in it opens as it was.
        all.turn(2);
        assert_eq!(all.seen(), ["a+", "c+", "z+", "b2.txt", "b10.txt"]);
        all.turn(2);
        assert_eq!(all.seen()[3], " in-");
        let z = all.tree.node(all.tree.rows[2]);
        assert!(!z.is_own && all.tree.node(all.tree.rows[0]).is_own);
        let (path, end) = all.tree.path(&all.items, &all.reading, all.tree.rows[3]);
        assert_eq!((path.as_str(), end), ("z/in", None));
        let sum = sum(&all.items, &all.reading);
        assert_eq!((sum.files, sum.folders, sum.size), (5, 4, Some(5)));
    }

    #[test]
    fn all_of_the_same_name_are_there_and_say_so() {
        let mut all = All::of(&[
            b"a", b"a", b"a", b"A", b"b", b"b/c", b"d/", b"d/", b"d/e", b"f/", b"f/g",
        ]);
        let seen = ["b+*", "d+*", "d*", "f+", "a*", "a*", "a*", "A", "b*"];
        let mut now = all.seen();
        now[4..8].sort_by_key(|name| !name.contains('*'));
        assert_eq!(now, seen);
        all.turn(1);
        assert_eq!(all.seen()[2], " e");
        let sum = sum(&all.items, &all.reading);
        assert_eq!((sum.files, sum.folders), (8, 4));
    }

    #[test]
    fn files_in_the_same_folder_still_count_in_full() {
        let mut duplicate = item(b"a/b/file");
        duplicate.size = None;
        duplicate.locked = true;
        duplicate.name.sure = true;
        let reading = Reading::new(Encoding::BIG5, Some(Code::UTF_8));
        let count = |more: &[Item]| {
            let mut items = Items::default();
            let first = [item(b"a/b/."), item(b"a/b/file")];
            items.add(&part(&first), |_| (), |_| ());
            items.add(&part(more), |_| (), |_| ());
            sum(&items, &reading)
        };
        let other = item(b"a/c/file");
        let folder = item(b"a/c/");
        let grouped = count(&[duplicate, other, folder, folder]);
        assert_eq!(grouped, count(&[other, duplicate, folder, folder]));
        assert_eq!(
            grouped,
            Sum {
                files: 4,
                folders: 4,
                size: Some(3),
                unknown: 1,
                locked: true,
                ..Sum::default()
            }
        );
    }

    #[test]
    fn the_same_bytes_can_be_different_folders() {
        let mut sure = item(b"\xA5\\d/x");
        sure.name.sure = true;
        let mut items = Items::default();
        items.add(&part(&[sure, item(b"\xA5\\d/y")]), |_| (), |_| ());
        // In Big5 the first two bytes together are 功.
        let big5 = Reading::new(Encoding::BIG5, Some(Code::Of(Encoding::BIG5)));
        let utf8 = Reading::new(Encoding::BIG5, Some(Code::UTF_8));
        let one = sum(&items, &big5);
        let other = sum(&items, &utf8);
        assert_eq!((one.folders, one.broken), (3, false));
        assert_eq!((other.folders, other.broken), (2, true));
    }

    #[test]
    fn names_that_differ_only_at_their_end_are_not_the_same() {
        let long = |end: &str| [&[b'x'; 5 * LETTERS][..], end.as_bytes()].concat();
        let odd = |end: &str| [b"/", &long(end)[..]].concat();
        let mut middle = long(".exe");
        middle[LETTERS * 9 / 2] = b'y';
        let mut all = All::of(&[
            &long(".txt"),
            &long(".exe"),
            &long(".exe"),
            &middle,
            &long("\\"),
            &odd(".txt"),
            &odd(".exe"),
        ]);
        all.turn(0);
        let seen = all.seen();
        let ends = |of: &str| seen.iter().filter(|name| name.ends_with(of)).count();
        assert_eq!((ends(".txt"), ends(".exe*"), ends(".exe")), (2, 2, 2));
        assert!(seen[3].ends_with("\\+"), "{}", seen[3]);
        let sum = sum(&all.items, &all.reading);
        assert_eq!((sum.files, sum.folders), (6, 1));

        // The same one, however its folder is written, and others beside it in the order of their ends.
        let in_folder = |path: &str, end: &str| [path.as_bytes(), &long(end)].concat();
        let mut all = All::of(&[
            &in_folder("d/", ".txt"),
            &in_folder("d/", ".exe"),
            &in_folder("d\\", ".txt"),
            &in_folder("./d//./", ".txt"),
            &in_folder("d/", ".doc"),
            &in_folder("e/", ".doc"),
        ]);
        all.turn(0);
        let seen = all.seen();
        let ends: Vec<_> = seen[1..6]
            .iter()
            .map(|n| n.rsplit('.').next().unwrap())
            .collect();
        // Of the first one there is less, for more of what is kept is its folder.
        assert_eq!(ends, ["txt*", "doc", "exe", "txt*", "txt*"]);
    }

    #[test]
    fn long_names_are_the_same_only_if_they_are_read_and_written_so() {
        let count = |names: &[(&[u8], bool)], code| {
            let mut items = Items::default();
            let one = |(name, sure): &(&[u8], bool)| {
                let bytes = [name, &[b'x'; 5 * LETTERS][..]].concat();
                (bytes, *sure)
            };
            let bytes: Vec<_> = names.iter().map(one).collect();
            let all: Vec<_> = bytes
                .iter()
                .map(|(bytes, sure)| Item {
                    name: Name::new(bytes, *sure),
                    ..item(b"")
                })
                .collect();
            items.add(&part(&all), |_| (), |_| ());
            let reading = Reading::new(Encoding::BIG5, Some(code));
            let mut all = All {
                tree: Tree::new(&items, &reading),
                items,
                reading,
            };
            all.open_everything();
            all.seen().iter().filter(|name| name.ends_with('*')).count()
        };
        let (utf8, big5) = (Code::UTF_8, Code::Of(Encoding::BIG5));
        let e = "é".as_bytes();
        assert_eq!(count(&[(e, true), (e, false)], utf8), 2);
        assert_eq!(count(&[(e, true), (e, false)], big5), 0);
        assert_eq!(count(&[(e, false), (e, false)], big5), 2);
        assert_eq!(count(&[(b"a", true), (b"a", false)], big5), 2);
        // From the root of the disk, and on another computer.
        let (root, server) = (&b"\\server\\share\\"[..], &b"\\\\server\\share\\"[..]);
        for code in [utf8, big5] {
            assert_eq!(count(&[(root, false), (server, false)], code), 0);
            assert_eq!(count(&[(server, false), (server, true)], code), 2);
        }
    }

    #[test]
    fn what_is_selected_is_seen_in_a_folder_that_was_closed() {
        let sure = Item {
            name: Name::new("Ñ/in/a".as_bytes(), true),
            ..item(b"")
        };
        let mut all = All::of(&[]);
        // "功能/說明.txt", which is in "Ñ" as well in the other encoding.
        let name = b"\xA5\x5C\xAF\xE0/\xBB\xA1\xA9\xFA.txt";
        all.items.add(&part(&[sure, item(name)]), |_| (), |_| ());
        all.reading = Reading::new(Encoding::BIG5, Some(Code::Of(Encoding::BIG5)));
        all.tree = Tree::new(&all.items, &all.reading);
        all.open_everything();
        let row = |all: &All, name: &str| all.seen().iter().position(|n| n.trim() == name);
        let closed = row(&all, "Ñ-").unwrap();
        all.turn(closed);
        let n = all.tree.rows[row(&all, "說明.txt").unwrap()];
        let place = all.tree.place(&all.items, &all.reading, n);
        let opened = all.tree.opened(&all.items, &all.reading);
        let other = Reading::new(Encoding::BIG5, Some(Code::Ibm437));
        let mut tree = Tree::new(&all.items, &other);
        tree.open_all(&all.items, &other, &opened);
        tree.reveal(&all.items, &other, place);
        let row = tree.row(&all.items, &other, place).unwrap();
        let node = tree.node(tree.rows[row]);
        assert_eq!((node.item, node.deep, node.what), (1, 2, What::One));
    }

    #[test]
    fn odd_names_are_together_and_whole() {
        let mut all = All::of(&[
            b"a/b",
            b"../../a.txt",
            b"/etc/a",
            b"Z:\\a.txt",
            b"\\\\server\\share\\a",
            b"a:b",
            b"./b.txt",
            b"CON",
            b"end ",
            b"",
            b"a/../",
            b"/etc/a",
        ]);
        assert_eq!(all.seen()[..2], ["名称异常的项目+", "a+"]);
        all.turn(0);
        let mut odd = all.seen()[1..9].to_vec();
        odd.sort();
        let mut names = [
            " ../../a.txt",
            " /etc/a*",
            " /etc/a*",
            " Z:\\a.txt",
            " \\\\server\\share\\a",
            " a/../",
            " a:b",
        ]
        .map(String::from);
        names.sort();
        assert_eq!(odd[..], [names.to_vec(), vec!["a+".into()]].concat()[..]);
        let mut rest = all.seen()[9..].to_vec();
        rest.sort();
        assert_eq!(rest, ["CON", "b.txt", "end ", "（没有名称）"]);
        let sum = sum(&all.items, &all.reading);
        assert_eq!((sum.files, sum.folders), (11, 2));
    }

    #[test]
    fn what_is_very_deep_is_in_the_last_folder_there_is() {
        let path = |deep: usize| format!("{}f", "a/".repeat(deep - 1)).into_bytes();
        let (last, over, far) = (path(64), path(65), path(1_000));
        let mut all = All::of(&[&last, &over, &far]);
        all.open_everything();
        let seen = all.seen();
        assert_eq!(seen.len(), 63 + 3);
        let deep = |row: usize| all.tree.node(all.tree.rows[row]).deep;
        assert_eq!((deep(62), deep(63), deep(65)), (62, 63, 63));
        let names: Vec<_> = seen[63..].iter().map(|name| name.trim()).collect();
        assert_eq!(names[0], format!("{}f", "a/".repeat(936)));
        assert_eq!(names[1..], ["a/f", "f"]);
        let sum = sum(&all.items, &all.reading);
        assert_eq!((sum.files, sum.folders), (3, 63));
    }

    #[test]
    fn a_very_long_name_has_its_end() {
        let just = [&b"a/"[..], &[b'x'; LETTERS - 6], b".exe"].concat();
        let over = [&b"a/"[..], &[b'x'; LETTERS - 5], b".exe"].concat();
        let long = [&[b'y'; 5 * LETTERS][..], b".scr"].concat();
        let mut all = All::of(&[&just, &over, &long]);
        all.open_everything();
        let path = |row: usize| all.tree.path(&all.items, &all.reading, all.tree.rows[row]);
        assert_eq!(path(1), (String::from_utf8(just).unwrap(), None));
        let end = |last: &str, letter: &str| Some(format!("{}{last}", letter.repeat(LAST - 4)));
        let (seen, last) = path(2);
        assert_eq!((seen.len(), last), (LETTERS, end(".exe", "x")));
        let (seen, last) = path(3);
        assert_eq!((seen.len(), last), (LETTERS, end(".scr", "y")));
        assert!(all.seen()[3].ends_with("yyy.scr"));
    }

    #[test]
    fn more_of_them_leave_what_is_open_and_selected() {
        let mut items = Items::default();
        let reading = Reading::new(Encoding::BIG5, Some(Code::UTF_8));
        let names: Vec<Vec<u8>> = (0..300)
            .map(|n| format!("{}/{}/{n}", 100 - n % 7, n % 5).into_bytes())
            .collect();
        let mut tree = Tree::new(&items, &reading);
        let mut held = None;
        let label =
            |items: &_, tree: &Tree, row: usize| tree.label(items, &reading, tree.rows[row]);
        for (n, some) in names.chunks(20).enumerate() {
            let some: Vec<_> = some.iter().map(|name| item(name)).collect();
            items.add(&part(&some), |_| (), |_| ());
            let opened = tree.opened(&items, &reading);
            tree = Tree::new(&items, &reading);
            tree.open_all(&items, &reading, &opened);
            assert_eq!(tree.opened(&items, &reading), opened, "{n}");
            if n == 0 {
                for row in [3, 5] {
                    let n = tree.rows[row];
                    tree.turn(&items, &reading, n);
                }
                let place = tree.place(&items, &reading, tree.rows[6]);
                held = Some((place, label(&items, &tree, 6)));
            }
            let (place, name) = held.as_ref().unwrap();
            let row = tree.row(&items, &reading, *place).unwrap();
            assert_eq!(&label(&items, &tree, row), name);
            assert!(row >= 6 && tree.node(tree.rows[row]).deep == 2);
        }
        // Of one whose folder is closed that is what is left.
        let folder = tree.rows[3];
        tree.turn(&items, &reading, folder);
        assert_eq!(tree.row(&items, &reading, held.unwrap().0), Some(3));
    }

    /// What is counted in all is what one finds who opens everything.
    #[test]
    fn the_sum_is_what_is_there() {
        let mut seed = 7_u32;
        let mut next = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as usize % n
        };
        let steps: [&[u8]; 9] = [
            b"a",
            b"b",
            b"/",
            b"\\",
            b".",
            b"..",
            b"\xA5\x5C",
            b"\xE5\x8A\x9F",
            b":",
        ];
        for _ in 0..1_500 {
            let names: Vec<Vec<u8>> = (0..next(12))
                .map(|_| {
                    let deep = if next(20) == 0 { 70 } else { 5 };
                    let some = (0..next(2 * deep)).flat_map(|at| {
                        // Seldom one of the last, for else all are odd.
                        let which = if next(12) == 0 {
                            next(9)
                        } else {
                            [0, 1, 6, 7][next(4)]
                        };
                        let slash: &[u8] = if at % 2 == 1 { b"/" } else { b"" };
                        [slash, steps[which]].concat()
                    });
                    some.collect()
                })
                .collect();
            let all: Vec<_> = names.iter().map(|name| item(name)).collect();
            let mut items = Items::default();
            items.add(&part(&all), |_| (), |_| ());
            for code in [Code::UTF_8, Code::Of(Encoding::BIG5), Code::Ibm437] {
                let reading = Reading::new(Encoding::BIG5, Some(code));
                let tree = Tree::new(&items, &reading);
                let mut all = All {
                    items: std::mem::take(&mut items),
                    reading,
                    tree,
                };
                all.open_everything();
                let sum = sum(&all.items, &all.reading);
                let is_folder = |n: &&u32| {
                    let node = all.tree.node(**n);
                    node.what == What::Folder
                        || node.what == What::One && all.items.is_folder(&all.reading, node.item)
                };
                let is_one = |n: &&u32| all.tree.node(**n).what != What::Odd;
                let folders = all.tree.rows.iter().filter(is_folder).count() as u64;
                let ones = all.tree.rows.iter().filter(is_one).count() as u64;
                let what = format!("{names:X?} {:?}", all.seen());
                assert_eq!(sum.folders, folders, "{what}");
                assert_eq!(sum.files, ones - folders, "{what}");
                let opened = all.tree.opened(&all.items, &all.reading);
                let mut again = Tree::new(&all.items, &all.reading);
                again.open_all(&all.items, &all.reading, &opened);
                assert_eq!(again.rows.len(), all.tree.rows.len(), "{what}");
                all.is_kept_in_others(next(1_000), &what);
                items = all.items;
            }
        }
    }
}

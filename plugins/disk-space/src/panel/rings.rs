//! The open folder and what is in it as slices around a middle.

use std::collections::{HashMap, VecDeque};

use ft_plugin_guest::core::ui::{Slice, HUES, WHOLE};
use lang::{tr, trf, Text};

use super::order::{Inside, Orders};
use super::source::{Entry, Id, Kind, Reading};
use super::words;

/// Rings around the middle. One more would be too narrow to press.
pub const DEEP: usize = 4;
/// A slice is at least this much of the circle, 0.6 %: less cannot be told from its neighbours. The others of a folder are one slice.
pub const THIN: u32 = 6_000;
/// They are not even that where all of them together are less than this.
const SLIVER: u32 = 1_000;
/// Slices altogether. FinalTools takes twice as many; more than this is not calm.
pub const MOST: usize = 300;

/// What a drive has besides the files that were found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extra {
    pub id: &'static str,
    pub label: &'static str,
    /// What its row says besides.
    pub about: &'static str,
    pub size: u64,
}

/// One that is on show, by the name it has there and in the list.
pub fn key(id: Id) -> String {
    format!("n{}", id.0)
}

pub fn parse(key: &str) -> Option<Id> {
    key.strip_prefix('n')?.parse().ok().map(Id)
}

pub fn small(files: u64) -> String {
    words::count(files, Text::new("个小文件", "small files"), "small file")
}

/// The folder that is open.
pub struct Open<'a> {
    pub reading: &'a dyn Reading,
    pub id: Id,
    pub inside: &'a Inside,
    /// What it and the extras are together: the whole way round.
    pub whole: u64,
    pub extras: &'a [Extra],
    /// Nothing more is being counted.
    pub done: bool,
}

struct Folder {
    id: Id,
    within: Option<u32>,
    share: u32,
    /// What it is altogether.
    size: u64,
    hue: u8,
    depth: usize,
}

/// One slice of a folder, before it has its place.
struct Piece {
    size: u64,
    slice: Slice,
    opens: Option<Id>,
}

/// Where among things of these sizes one of `size` goes, so that it is before the first smaller one.
pub fn place(mut sizes: impl ExactSizeIterator<Item = u64>, size: u64) -> usize {
    let all = sizes.len();
    sizes.position(|s| s < size).unwrap_or(all)
}

/// What is in it. `hues` are the colours of the first ring.
pub fn slices(
    open: &Open,
    orders: &mut Orders,
    hues: &HashMap<Id, u8>,
    name: impl Fn(&Entry) -> String,
) -> Vec<Slice> {
    let part = |size: u64| part(size, open.whole);
    let mut slices = Vec::new();
    // One ring after the other, so that the outer ones are what is given up where there are too many.
    let mut next = VecDeque::from([Folder {
        id: open.id,
        within: None,
        share: WHOLE,
        size: open.reading.entry(open.id).map_or(0, |e| e.size),
        hue: 0,
        depth: 1,
    }]);
    while let Some(folder) = next.pop_front() {
        let first = folder.within.is_none();
        let found;
        let inside = if first {
            open.inside
        } else {
            found = orders.inside(open.reading, folder.id, false, open.done);
            &found
        };
        let slice = |id: String, share, label, size, hue, rest| Slice {
            id,
            within: folder.within,
            share,
            label,
            value: words::size(size),
            hue,
            rest,
        };
        let (mut left, mut pieces, mut others, mut rest) = (folder.share, Vec::new(), 0, 0u64);
        for entry in &inside.entries {
            // While they are being counted, those in a folder may already be more than it.
            let share = part(entry.size).min(left);
            let is_small = entry.kind == Kind::Small;
            if share < THIN {
                others += if is_small { entry.files } else { 1 };
                rest = rest.saturating_add(entry.size);
                continue;
            }
            left -= share;
            let own = hues.get(&entry.id).copied().filter(|_| first);
            let hue = own.unwrap_or(folder.hue);
            let label = if is_small {
                small(entry.files)
            } else {
                name(entry)
            };
            pieces.push(Piece {
                size: entry.size,
                slice: slice(key(entry.id), share, label, entry.size, hue, is_small),
                opens: (entry.kind == Kind::Folder).then_some(entry.id),
            });
        }
        if inside.more {
            // Those that were not even asked for as well.
            let shown = pieces.iter().map(|p: &Piece| p.size).sum();
            rest = rest.max(folder.size.saturating_sub(shown));
        }
        let mut grey = |id: String, label: String, size: u64| {
            let share = part(size).min(left);
            left -= share;
            (share >= SLIVER).then(|| Piece {
                size,
                slice: slice(id, share, label, size, folder.hue, true),
                opens: None,
            })
        };
        for extra in open.extras.iter().filter(|_| first) {
            let at = place(pieces.iter().map(|p: &Piece| p.size), extra.size);
            if let Some(piece) = grey(extra.id.into(), extra.label.into(), extra.size) {
                pieces.insert(at, piece);
            }
        }
        let label = if inside.more {
            tr!("其余较小的", "Other small items").into()
        } else {
            trf!(
                "其余 {}",
                "{}",
                words::count(others, Text::new("项", "other items"), "other item")
            )
        };
        pieces.extend(grey(format!("r{}", folder.id.0), label, rest));
        if !first && slices.len() + pieces.len() > MOST {
            continue;
        }
        for Piece { slice, opens, size } in pieces {
            if let Some(id) = opens.filter(|_| folder.depth < DEEP) {
                next.push_back(Folder {
                    id,
                    within: Some(slices.len() as u32),
                    share: slice.share,
                    size,
                    hue: slice.hue,
                    depth: folder.depth + 1,
                });
            }
            slices.push(slice);
        }
    }
    slices
}

fn part(size: u64, whole: u64) -> u32 {
    let share = u128::from(size) * u128::from(WHOLE) / u128::from(whole.max(1));
    share.min(u128::from(WHOLE)) as u32
}

/// Gives each of the first ring its colour: no two side by side have the same, nor any two of the largest, of which there are as
/// many as colours. One keeps the colour it has where that is so; `afresh` it goes by the places alone, so that the same drive looks
/// the same each time.
pub fn colour(open: &Open, hues: &mut HashMap<Id, u8>, afresh: bool) {
    let coloured = |e: &&Entry| e.kind != Kind::Small && part(e.size, open.whole) >= THIN;
    let ring: Vec<Id> = open
        .inside
        .entries
        .iter()
        .filter(coloured)
        .map(|e| e.id)
        .collect();
    if afresh {
        hues.retain(|id, _| !ring.contains(id));
    }
    let many = usize::from(HUES);
    let mut given: Vec<u8> = Vec::with_capacity(ring.len());
    for (n, id) in ring.iter().enumerate() {
        // What is grey between them does not count: it may be as thin as a line.
        let closes = n + 1 == ring.len();
        let near = |h: &u8| given.last() == Some(h) || closes && given.first() == Some(h);
        let fits = |h: &u8| !near(h) && (n >= many || !given.contains(h));
        // One that comes after it is not to lose its own for this.
        let until = many.max(n + 2).min(ring.len());
        let after = &ring[n + 1..until];
        let wanted = |h: u8| after.iter().any(|id| hues.get(id) == Some(&h));
        let used = |h: u8| given.iter().filter(|g| **g == h).count();
        let own = hues.get(id).copied().filter(fits);
        let new = || {
            (0..HUES)
                .filter(fits)
                .min_by_key(|h| (wanted(*h), used(*h), *h))
        };
        let hue = own.or_else(new).unwrap_or(0);
        given.push(hue);
        hues.insert(*id, hue);
    }
}

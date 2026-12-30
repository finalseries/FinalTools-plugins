//! The open folder and what is in it as slices around a middle.

use std::collections::{HashMap, VecDeque};

use ft_plugin_guest::core::ui::{Slice, HUES, WHOLE};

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
/// Entries of a folder that are looked at. No more than 166 can be [`THIN`]; the others are for how many are left.
const LOOK: usize = 400;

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
    format!("{} 个小文件", words::count(files))
}

struct Folder {
    id: Id,
    within: Option<u32>,
    share: u32,
    hue: u8,
    depth: usize,
}

/// What is in `open`, of which there is `whole`. `hues` are the colours that were given so far: one keeps its own while others
/// pass it.
pub fn slices(
    reading: &dyn Reading,
    open: Id,
    whole: u64,
    extras: &[Extra],
    hues: &mut HashMap<Id, u8>,
    name: impl Fn(&Entry) -> String,
) -> Vec<Slice> {
    let part = |size: u64| {
        let share = u128::from(size) * u128::from(WHOLE) / u128::from(whole.max(1));
        share.min(u128::from(WHOLE)) as u32
    };
    let mut slices = Vec::new();
    // One ring after the other, so that the outer ones are what is given up where there are too many.
    let mut next = VecDeque::from([Folder {
        id: open,
        within: None,
        share: WHOLE,
        hue: 0,
        depth: 1,
    }]);
    while let Some(folder) = next.pop_front() {
        let all = reading.children(folder.id, LOOK);
        let first = folder.within.is_none();
        let (mut left, mut own, mut others, mut rest) = (folder.share, Vec::new(), 0, 0u64);
        for entry in &all {
            // While they are being counted, those in a folder may already be more than it.
            let share = part(entry.size).min(left);
            if share >= THIN {
                left -= share;
                own.push((entry, share));
            } else {
                let small = entry.kind == Kind::Small;
                others += if small { entry.files } else { 1 };
                rest = rest.saturating_add(entry.size);
            }
        }
        let beside: Vec<_> = extras.iter().filter(|_| first).collect();
        if !first && slices.len() + own.len() + 1 > MOST {
            continue;
        }
        if first {
            colour(&own, hues);
        }
        for (entry, share) in own {
            let own = hues.get(&entry.id).copied().filter(|_| first);
            let hue = own.unwrap_or(folder.hue);
            if entry.kind == Kind::Folder && folder.depth < DEEP {
                next.push_back(Folder {
                    id: entry.id,
                    within: Some(slices.len() as u32),
                    share,
                    hue,
                    depth: folder.depth + 1,
                });
            }
            let small = entry.kind == Kind::Small;
            slices.push(Slice {
                id: key(entry.id),
                within: folder.within,
                share,
                label: if small {
                    small_label(entry)
                } else {
                    name(entry)
                },
                value: words::size(entry.size),
                hue,
                rest: small,
            });
        }
        let mut gathered = |id: String, label: String, size: u64| {
            let share = part(size).min(left);
            if share >= SLIVER {
                left -= share;
                slices.push(Slice {
                    id,
                    within: folder.within,
                    share,
                    label,
                    value: words::size(size),
                    hue: folder.hue,
                    rest: true,
                });
            }
        };
        let label = if all.len() < LOOK {
            format!("其余 {} 项", words::count(others))
        } else {
            "其余较小的".into()
        };
        gathered(format!("r{}", folder.id.0), label, rest);
        for extra in beside {
            gathered(extra.id.into(), extra.label.into(), extra.size);
        }
    }
    slices
}

fn small_label(entry: &Entry) -> String {
    small(entry.files)
}

/// Gives each that has none the colour that the fewest beside it have.
fn colour(ring: &[(&Entry, u32)], hues: &mut HashMap<Id, u8>) {
    let ring = || ring.iter().filter(|(e, _)| e.kind != Kind::Small);
    let mut used = [0u32; HUES as usize];
    for (entry, _) in ring() {
        if let Some(hue) = hues.get(&entry.id) {
            used[usize::from(*hue)] += 1;
        }
    }
    for (entry, _) in ring() {
        hues.entry(entry.id).or_insert_with(|| {
            let hue = (0..used.len()).min_by_key(|h| (used[*h], *h)).unwrap_or(0);
            used[hue] += 1;
            hue as u8
        });
    }
}

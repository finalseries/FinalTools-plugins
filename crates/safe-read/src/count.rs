//! Counts what is in a folder and below. No file is opened. A folder is, only to be listed and as itself: a link that takes
//! its place meanwhile is not gone through. What is online is not brought here.

use crate::facts::{Count, Halt};
use crate::location::MAX_PATH;
use crate::reason::Reason;
use crate::win;

/// So many are counted and no more.
pub const ITEMS: u64 = 500_000;

/// One of a folder's list.
struct Listed<'a> {
    attributes: u32,
    /// Of its reparse point, if it has one.
    tag: u32,
    size: u64,
    /// In UTF-16, two bytes each.
    name: &'a [u8],
}

/// Goes through what [`win::list`] wrote.
/// <https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_full_dir_info>
fn listed(list: &[u8]) -> impl Iterator<Item = Listed<'_>> {
    const REPARSE_POINT: u32 = 0x400;
    let mut rest = Some(list);
    std::iter::from_fn(move || {
        let this = rest.take()?;
        let long = |at: usize| Some(u32::from_le_bytes(*this.get(at..)?.first_chunk()?));
        let next = long(0)? as usize;
        let attributes = long(56)?;
        let name = this.get(68..68 + long(60)? as usize)?;
        let one = Listed {
            attributes,
            tag: if attributes & REPARSE_POINT != 0 {
                long(64)?
            } else {
                0
            },
            size: u64::from_le_bytes(*this.get(40..)?.first_chunk()?),
            name,
        };
        // Less than one is long leads nowhere.
        rest = this.get(next..).filter(|_| next >= 68);
        Some(one)
    })
}

/// Counts what is below `root`, a path as [`crate::location::Location`] writes it. `so_far` is told after every piece of a
/// list. An error is why the folder itself has no list.
pub(crate) fn count(
    root: &[u16],
    most: u64,
    mut so_far: impl FnMut(&Count),
) -> Result<Option<Halt>, Reason> {
    const SLASH: u16 = b'\\' as u16;
    let mut count = Count::default();
    let mut buffer = vec![0_u64; 8 << 10];
    let mut path = root.to_vec();
    // Where the path of each folder on the way to this one ends; and those that are still to be listed, by the number of
    // folders they are in. The last found is the next, so the way to it is always the one there is.
    let mut ends = vec![path.len()];
    let mut todo: Vec<(usize, Box<[u16]>)> = Vec::new();
    loop {
        let is_root = ends.len() == 1;
        let folder = if path.len() < MAX_PATH {
            win::open_list(&path)
        } else {
            Err(0)
        };
        let folder = match folder {
            Ok(folder) if !is_root && win::is_link_tag(win::tag(&folder)) => {
                count.links += 1;
                None
            }
            Ok(folder) => Some(folder),
            Err(error) if is_root => return Err(Reason::of(error)),
            Err(_) => {
                count.closed += 1;
                None
            }
        };
        let mut is_first = true;
        while let Some(folder) = &folder {
            let list = match win::list(folder, &mut buffer) {
                Ok(Some(list)) => list,
                Ok(None) => break,
                Err(error) if is_root && is_first => return Err(Reason::of(error)),
                Err(_) => {
                    count.closed += 1;
                    break;
                }
            };
            is_first = false;
            for one in listed(list) {
                let name = one.name.as_chunks::<2>().0.iter();
                let name: Box<[u16]> = name.map(|&c| u16::from_le_bytes(c)).collect();
                const DOT: u16 = b'.' as u16;
                if matches!(*name, [DOT] | [DOT, DOT]) {
                    continue;
                }
                let is_folder = one.attributes & win::DIRECTORY != 0;
                if is_folder {
                    count.folders += 1;
                } else {
                    count.files += 1;
                }
                if win::is_link_tag(one.tag) {
                    count.links += 1;
                } else if !is_folder {
                    count.bytes = count.bytes.saturating_add(one.size);
                    count.online += u64::from(win::is_online(one.attributes));
                } else if win::is_online(one.attributes) {
                    count.unlisted += 1;
                } else {
                    todo.push((ends.len(), name));
                }
                if count.items() >= most {
                    so_far(&count);
                    return Ok(Some(Halt::Items));
                }
            }
            so_far(&count);
        }
        drop(folder);
        so_far(&count);
        let Some((depth, name)) = todo.pop() else {
            return Ok(None);
        };
        ends.truncate(depth);
        path.truncate(ends[depth - 1]);
        if path.last() != Some(&SLASH) {
            path.push(SLASH);
        }
        path.extend_from_slice(&name);
        ends.push(path.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::location::Location;
    use crate::testing::Folder;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    fn wide(path: &Path) -> Vec<u16> {
        let at = Location::parse(path.as_os_str()).unwrap();
        at.path().encode_wide().collect()
    }

    fn counted(path: &Path, most: u64) -> (Count, Result<Option<Halt>, Reason>) {
        let mut last = Count::default();
        let end = count(&wide(path), most, |c| last = *c);
        (last, end)
    }

    #[test]
    fn every_level_is_counted_and_the_folder_itself_is_not() {
        let folder = Folder::new();
        assert_eq!(counted(&folder.0, ITEMS), (Count::default(), Ok(None)));
        std::fs::create_dir_all(folder.0.join(r"a\b")).unwrap();
        std::fs::create_dir(folder.0.join("empty")).unwrap();
        for (name, size) in [("1", 3), (r"a\2", 5), (r"a\b\3", 7), (r"a\b\none", 0)] {
            std::fs::write(folder.0.join(name), vec![0; size]).unwrap();
        }
        let all = Count {
            files: 4,
            folders: 3,
            bytes: 15,
            ..Count::default()
        };
        assert_eq!(counted(&folder.0, ITEMS), (all, Ok(None)));
        assert_eq!(counted(&folder.0, 8).1, Ok(None));
        // As many as may be is as many as that.
        for most in [7, 3, 1] {
            let (some, end) = counted(&folder.0, most);
            assert_eq!((some.items(), end), (most, Ok(Some(Halt::Items))));
        }
        let none = folder.0.join("nowhere");
        assert_eq!(counted(&none, ITEMS).1, Err(Reason::NotFound));
    }

    #[test]
    fn a_list_is_read_within_its_bounds() {
        let one = |next: u32, attributes: u32, name: &str| {
            let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let mut list = vec![0; 68];
            list[..4].copy_from_slice(&next.to_le_bytes());
            list[40] = 9;
            list[56..60].copy_from_slice(&attributes.to_le_bytes());
            list[60..64].copy_from_slice(&(name.len() as u32).to_le_bytes());
            list[64] = 5;
            list.extend(name);
            list
        };
        let list = [one(72, 0x20, "ab"), one(0, 0x410, "c"), vec![0; 90]].concat();
        let all: Vec<_> = listed(&list)
            .map(|l| (l.tag, l.size, l.name.len()))
            .collect();
        assert_eq!(all, [(0, 9, 4), (5, 9, 2)]);
        for cut in 0..142 {
            let _ = listed(&list[..cut]).count();
        }
        for next in [1, 67, u32::MAX] {
            assert_eq!(listed(&one(next, 0, "ab")).count(), 1);
        }
        let mut long = one(0, 0, "ab");
        long[60] = 200;
        assert_eq!(listed(&long).count(), 0);
    }
}

//! The pictures that were made before, kept in the plug-in's own folder: the panel shows them with its first tree, instead
//! of one after another once Windows has made each again. One file has them all, since one is read faster than many.
//!
//! What is kept is only a copy. A file that is damaged or of another version is as good as none.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ};

use crate::mixer::Icon;

const NAME: &str = "icons";
/// The first bytes of the file. Another number for another form.
const FORM: &[u8] = b"ft-volume-icons-1\n";
/// Pictures kept, those asked for last.
const MAX_KEPT: usize = 128;
/// Bytes of the file. A picture has some 4 KB.
const MAX_FILE: u64 = 4 * 1024 * 1024;
/// How long, in nanoseconds, a picture is good for that nothing tells the age of.
const DAY: u64 = 86_400_000_000_000;

/// When a file was changed last, and its length: another one after an update.
pub type Stamp = (u64, u64);

#[derive(Clone)]
struct Entry {
    icon: Icon,
    /// Of the file the picture is from, when it is known.
    stamp: Option<Stamp>,
    /// When it was made, and when it was asked for last, in nanoseconds since 1970: two panels may do so in one second.
    made: u64,
    asked: u64,
    /// The program's own, and not what stands for one that has none.
    own: bool,
    png: Arc<[u8]>,
    /// What this panel did with it since it was read or written.
    since: Since,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Since {
    Nothing,
    Asked,
    Made,
}

#[derive(Default)]
pub struct Kept {
    folder: PathBuf,
    all: Vec<Entry>,
}

impl Kept {
    /// Those in `folder`. With an empty one nothing is read or written.
    pub fn read(folder: &Path) -> Kept {
        Kept {
            folder: folder.into(),
            all: written(folder),
        }
    }

    pub fn pictures(&self) -> HashMap<Icon, Arc<[u8]>> {
        let one = |e: &Entry| (e.icon.clone(), e.png.clone());
        self.all.iter().map(one).collect()
    }

    /// Whether the picture of `icon`, whose file has this `stamp` now, need not be made again.
    pub fn is_current(&mut self, icon: &Icon, stamp: Option<Stamp>) -> bool {
        let Some(kept) = self.all.iter_mut().find(|e| e.icon == *icon) else {
            return false;
        };
        kept.asked = now();
        if kept.since == Since::Nothing {
            kept.since = Since::Asked;
        }
        let told = kept.own && stamp.is_some();
        // One from the future is of a clock that was wrong.
        let age = kept.asked.checked_sub(kept.made);
        kept.stamp == stamp && (told || age.is_some_and(|age| age < DAY))
    }

    /// Keeps a picture. Whether it is another one than before.
    pub fn put(&mut self, icon: Icon, stamp: Option<Stamp>, own: bool, png: &[u8]) -> bool {
        let before = self.all.iter().position(|e| e.icon == icon);
        let before = before.map(|at| self.all.remove(at));
        let made = now();
        self.all.push(Entry {
            icon,
            stamp,
            made,
            asked: made,
            own,
            png: png.into(),
            since: Since::Made,
        });
        before.is_none_or(|b| *b.png != *png)
    }

    /// Writes them down together with what is written by now: a panel that was closed may end after the next one has written.
    /// Of each icon the picture made last stays, and of all the pictures those asked for last. When it fails they are made
    /// again the next time.
    pub fn write(&mut self) {
        if self.folder.as_os_str().is_empty() {
            return;
        }
        let new = self.folder.join("icons.new");
        let Some(mut file) = alone(&new) else {
            return;
        };
        let before = written(&self.folder);
        let all = together(&before, &self.all, now());
        let times = |all: &[Entry]| all.iter().map(|e| (e.made, e.asked)).collect::<Vec<_>>();
        // The old file stays whole until the new one is.
        let done = times(&all) != times(&before)
            && file.write_all(&bytes(&all)).is_ok()
            && fs::rename(&new, self.folder.join(NAME)).is_ok();
        if !done {
            let _ = fs::remove_file(&new);
        }
        // Only the file has the merged set. The panel already took its own snapshot, so a
        // picture imported from another worker would be skipped without ever reaching it.
        self.all.iter_mut().for_each(|e| e.since = Since::Nothing);
        if self.all.len() > MAX_KEPT {
            self.all.sort_by_key(|e| e.asked);
            self.all.drain(..self.all.len() - MAX_KEPT);
        }
    }
}

/// The file at `new`, empty, which nobody else has until it is closed or has another name: another panel's process, or an
/// earlier thread of this one, may be writing too. None when that takes too long.
fn alone(new: &Path) -> Option<File> {
    let mut open = File::options();
    open.write(true).create(true).truncate(true);
    // It is renamed while it is open, and may be read by its new name at once.
    open.share_mode(FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0);
    (0..50).find_map(|n| {
        if n > 0 {
            thread::sleep(Duration::from_millis(10));
        }
        open.open(new).ok()
    })
}

/// What is `there` with what a panel did, those asked for last at the end. What it only read is not its to say: it may be
/// older than what is there.
fn together(there: &[Entry], own: &[Entry], now: u64) -> Vec<Entry> {
    // What is later than now is of a clock that was wrong, and comes before everything else.
    let real = |time: u64| if time > now { 0 } else { time };
    let mut all = there.to_vec();
    for e in own.iter().filter(|e| e.since != Since::Nothing) {
        let Some(same) = all.iter_mut().find(|t| t.icon == e.icon) else {
            all.push(e.clone());
            continue;
        };
        let asked = real(same.asked).max(real(e.asked));
        if e.since == Since::Made && real(e.made) > real(same.made) {
            *same = e.clone();
        }
        same.asked = asked;
    }
    all.iter_mut().for_each(|e| e.since = Since::Nothing);
    all.sort_by_key(|e| real(e.asked));
    all.drain(..all.len().saturating_sub(MAX_KEPT));
    all
}

fn written(folder: &Path) -> Vec<Entry> {
    let file = folder.join(NAME);
    let fits = |m: fs::Metadata| m.len() <= MAX_FILE;
    let kept = !folder.as_os_str().is_empty() && fs::metadata(&file).is_ok_and(fits);
    let bytes = kept.then(|| fs::read(&file).ok()).flatten();
    bytes.and_then(|b| parse(&b)).unwrap_or_default()
}

fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |n| n.as_nanos() as u64)
}

/// The form, a sum of the rest, and the rest: for each picture its numbers, its name and its bytes.
fn bytes(all: &[Entry]) -> Vec<u8> {
    let mut rest = Vec::new();
    for e in all {
        let (kind, name) = match &e.icon {
            Icon::Shell(name) => (0, name),
            Icon::In(place) => (1, place),
        };
        let (changed, length) = e.stamp.unwrap_or_default();
        rest.extend([kind, e.stamp.is_some().into(), e.own.into()]);
        for number in [changed, length, e.made, e.asked] {
            rest.extend(number.to_le_bytes());
        }
        for part in [name.as_bytes(), &e.png] {
            rest.extend((part.len() as u32).to_le_bytes());
            rest.extend(part);
        }
    }
    [FORM, &sum(&rest).to_le_bytes(), &rest].concat()
}

/// None when anything in it is not as it was written.
fn parse(file: &[u8]) -> Option<Vec<Entry>> {
    let mut rest = file.strip_prefix(FORM)?;
    let whole = number(&mut rest)?;
    if sum(rest) != whole {
        return None;
    }
    let mut all = Vec::new();
    while !rest.is_empty() {
        let &[kind, stamped, own] = take(&mut rest, 3)? else {
            return None;
        };
        let stamp = (number(&mut rest)?, number(&mut rest)?);
        let (made, asked) = (number(&mut rest)?, number(&mut rest)?);
        let name = String::from_utf8(part(&mut rest)?.into()).ok()?;
        all.push(Entry {
            icon: match kind {
                0 => Icon::Shell(name),
                _ => Icon::In(name),
            },
            stamp: (stamped != 0).then_some(stamp),
            made,
            asked,
            own: own != 0,
            png: part(&mut rest)?.into(),
            since: Since::Nothing,
        });
    }
    Some(all)
}

fn take<'a>(from: &mut &'a [u8], length: usize) -> Option<&'a [u8]> {
    let (taken, rest) = from.split_at_checked(length)?;
    *from = rest;
    Some(taken)
}

fn number(from: &mut &[u8]) -> Option<u64> {
    Some(u64::from_le_bytes(take(from, 8)?.try_into().ok()?))
}

fn part<'a>(from: &mut &'a [u8]) -> Option<&'a [u8]> {
    let length = u32::from_le_bytes(take(from, 4)?.try_into().ok()?);
    take(from, length as usize)
}

/// FNV-1a: against a file that was written in part, not against a person.
fn sum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |sum, byte| {
        (sum ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A folder of the test's own, gone after it.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Folder {
            let name = format!("ft-volume-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            fs::create_dir_all(&folder).unwrap();
            Folder(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn shell(name: &str) -> Icon {
        Icon::Shell(name.into())
    }

    #[test]
    fn a_picture_is_there_the_next_time() {
        let folder = Folder::new("next");
        let mut kept = Kept::read(&folder.0);
        assert!(kept.pictures().is_empty());
        let system = Icon::In("a.dll,-1".into());
        assert!(kept.put(shell("音乐"), Some((1, 2)), true, b"music"));
        assert!(kept.put(system.clone(), None, true, b"system"));
        kept.write();
        let mut kept = Kept::read(&folder.0);
        let pictures = kept.pictures();
        assert_eq!(pictures.len(), 2);
        assert_eq!(*pictures[&shell("音乐")], *b"music");
        assert_eq!(*pictures[&system], *b"system");
        assert!(kept.is_current(&shell("音乐"), Some((1, 2))));
        assert!(kept.is_current(&system, None));
        assert!(!kept.is_current(&shell("a.dll,-1"), None), "another kind");
        assert!(!kept.put(shell("音乐"), Some((1, 3)), true, b"music"));
        assert!(kept.put(shell("音乐"), Some((1, 3)), true, b"newer"));
        let files = fs::read_dir(&folder.0).unwrap().count();
        assert_eq!(files, 1, "nothing is left beside it");
    }

    #[test]
    fn a_picture_is_made_again_when_its_program_changed_or_nothing_tells() {
        let mut kept = Kept::default();
        kept.put(shell("own"), Some((1, 2)), true, b"1");
        kept.put(shell("app"), None, true, b"2");
        kept.put(shell("none"), Some((1, 2)), false, b"3");
        assert!(!kept.is_current(&shell("own"), Some((1, 3))));
        assert!(!kept.is_current(&shell("own"), None), "it is gone");
        for (name, stamp) in [("own", Some((1, 2))), ("app", None), ("none", Some((1, 2)))] {
            assert!(kept.is_current(&shell(name), stamp), "{name}");
        }
        for made in [now() - DAY, now() + DAY] {
            kept.all.iter_mut().for_each(|e| e.made = made);
            assert!(kept.is_current(&shell("own"), Some((1, 2))));
            assert!(!kept.is_current(&shell("app"), None));
            assert!(!kept.is_current(&shell("none"), Some((1, 2))));
        }
    }

    #[test]
    fn a_damaged_file_is_as_good_as_none() {
        let folder = Folder::new("damaged");
        let mut kept = Kept::read(&folder.0);
        kept.put(shell("a"), Some((1, 2)), true, b"picture");
        kept.write();
        let file = folder.0.join(NAME);
        let whole = fs::read(&file).unwrap();
        for length in 0..whole.len() {
            fs::write(&file, &whole[..length]).unwrap();
            // Nothing but the form and the sum of nothing would be an empty one.
            assert!(Kept::read(&folder.0).all.is_empty(), "{length}");
        }
        for at in 0..whole.len() {
            let mut other = whole.clone();
            other[at] ^= 0x10;
            assert!(parse(&other).is_none(), "{at}");
        }
        assert_eq!(parse(&whole).unwrap().len(), 1);
    }

    #[test]
    fn those_asked_for_last_are_kept() {
        let folder = Folder::new("many");
        let mut kept = Kept::read(&folder.0);
        for n in 0..MAX_KEPT {
            kept.put(shell(&n.to_string()), Some((1, 1)), true, b"x");
        }
        assert!(kept.is_current(&shell("0"), Some((1, 1))));
        kept.put(shell("new"), None, true, b"x");
        kept.write();
        let pictures = Kept::read(&folder.0).pictures();
        assert_eq!(pictures.len(), MAX_KEPT);
        assert!(pictures.contains_key(&shell("0")) && !pictures.contains_key(&shell("1")));
    }

    #[test]
    fn what_was_asked_for_is_the_last_to_go_the_next_time_too() {
        let folder = Folder::new("order");
        let mut kept = Kept::read(&folder.0);
        for n in 0..MAX_KEPT {
            kept.put(shell(&n.to_string()), Some((1, 1)), true, b"x");
        }
        kept.write();
        // A panel that shows only the oldest, and makes none.
        let mut kept = Kept::read(&folder.0);
        assert!(kept.is_current(&shell("0"), Some((1, 1))));
        kept.write();
        let mut kept = Kept::read(&folder.0);
        kept.put(shell("new"), None, true, b"x");
        kept.write();
        let pictures = Kept::read(&folder.0).pictures();
        assert!(pictures.contains_key(&shell("0")) && !pictures.contains_key(&shell("1")));
    }

    #[test]
    fn a_late_write_does_not_make_an_unseen_picture_current() {
        let folder = Folder::new("unseen");
        let mut late = Kept::read(&folder.0);
        let mut panel = Kept::read(&folder.0);
        let icon = shell("late");
        assert!(!panel.pictures().contains_key(&icon));
        late.put(icon.clone(), None, true, b"picture");
        late.write();
        panel.write();
        assert!(Kept::read(&folder.0).is_current(&icon, None));
        assert!(!panel.is_current(&icon, None));
        assert!(panel.put(icon, None, true, b"picture"));
    }

    #[test]
    fn a_panel_that_ends_late_takes_nothing_from_the_next() {
        let folder = Folder::new("late");
        let mut first = Kept::read(&folder.0);
        first.put(shell("both"), Some((1, 1)), true, b"old");
        first.write();
        let mut late = Kept::read(&folder.0);
        assert!(late.is_current(&shell("both"), Some((1, 1))));
        let mut next = Kept::read(&folder.0);
        next.put(shell("both"), Some((2, 2)), true, b"new");
        next.put(shell("next"), None, true, b"next");
        next.write();
        late.put(shell("late"), None, true, b"late");
        late.write();
        let pictures = Kept::read(&folder.0).pictures();
        assert_eq!(pictures.len(), 3);
        assert_eq!(*pictures[&shell("both")], *b"new");
    }

    #[test]
    fn of_two_panels_the_later_one_counts_whoever_writes_last() {
        let folder = Folder::new("two");
        let mut first = Kept::read(&folder.0);
        for n in 0..MAX_KEPT {
            first.put(shell(&n.to_string()), Some((1, 1)), true, b"x");
        }
        first.write();
        let mut late = Kept::read(&folder.0);
        let mut next = Kept::read(&folder.0);
        assert!(late.is_current(&shell("0"), Some((1, 1))));
        late.put(shell("1"), Some((2, 2)), true, b"old");
        for n in 2..MAX_KEPT {
            assert!(next.is_current(&shell(&n.to_string()), Some((1, 1))));
        }
        // In the same second.
        next.put(shell("1"), Some((3, 3)), true, b"new");
        next.write();
        late.write();
        let mut last = Kept::read(&folder.0);
        assert_eq!(*last.pictures()[&shell("1")], *b"new");
        last.put(shell("another"), None, true, b"x");
        last.write();
        let pictures = Kept::read(&folder.0).pictures();
        assert_eq!(pictures.len(), MAX_KEPT);
        assert!(!pictures.contains_key(&shell("0")), "asked for first");
    }

    #[test]
    fn a_picture_of_a_clock_that_was_wrong_is_replaced() {
        let folder = Folder::new("clock");
        let mut kept = Kept::read(&folder.0);
        kept.put(shell("app"), None, true, b"old");
        kept.all[0].made += DAY;
        kept.all[0].asked += DAY;
        fs::write(folder.0.join(NAME), bytes(&kept.all)).unwrap();
        let mut kept = Kept::read(&folder.0);
        assert!(!kept.is_current(&shell("app"), None));
        kept.put(shell("app"), None, true, b"new");
        kept.write();
        let mut kept = Kept::read(&folder.0);
        assert!(kept.is_current(&shell("app"), None));
        assert_eq!(*kept.pictures()[&shell("app")], *b"new");
    }

    #[test]
    fn what_a_panel_only_read_replaces_nothing() {
        let picture = |name: &str, time: u64, png: &[u8]| {
            let mut kept = Kept::default();
            kept.put(shell(name), None, true, png);
            let mut one = kept.all.remove(0);
            (one.made, one.asked) = (time, time);
            one
        };
        let read = |e: Entry| Entry {
            since: Since::Nothing,
            ..e
        };
        // Made at 105, and again at 101 once the clock was set back. The panel that read the first writes at 106.
        let there = [read(picture("app", 101, b"new"))];
        let old = picture("app", 105, b"old");
        for since in [Since::Nothing, Since::Asked] {
            let own = [
                Entry {
                    since,
                    ..old.clone()
                },
                picture("other", 106, b"x"),
            ];
            let all = together(&there, &own, 106);
            assert_eq!(all.len(), 2);
            let app = all.iter().find(|e| e.icon == shell("app")).unwrap();
            assert_eq!((app.made, &*app.png), (101, &b"new"[..]));
        }
        assert_eq!(together(&[], &[read(old)], 106).len(), 0);
    }

    #[test]
    fn panels_that_write_at_once_lose_nothing() {
        let folder = Folder::new("once");
        thread::scope(|all| {
            for n in 0..8 {
                let mut kept = Kept::read(&folder.0);
                all.spawn(move || {
                    kept.put(shell(&n.to_string()), None, true, &[n; 9000]);
                    kept.write();
                });
            }
        });
        assert_eq!(Kept::read(&folder.0).all.len(), 8);
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
    }

    #[test]
    fn without_a_folder_nothing_is_written() {
        let before = fs::read(NAME).ok();
        let mut kept = Kept::read(Path::new(""));
        kept.put(shell("a"), None, true, b"x");
        kept.write();
        assert_eq!(fs::read(NAME).ok(), before);
    }
}

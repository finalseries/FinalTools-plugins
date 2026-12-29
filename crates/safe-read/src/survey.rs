//! What can be known of a file without opening it to read: whether it is here or online only, whether it is a link and where
//! that leads, whether it is on another computer. A file whose content is online only is not fetched by any of this, and a
//! link to another computer is not followed there.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStringExt;

use crate::beside;
use crate::location::{Location, Root};
use crate::reason::Reason;
use crate::win::{self, Entry, Facts};

/// Links Windows follows one after another before it takes them for a circle.
pub(crate) const MAX_LINKS: usize = 63;
/// What Explorer calls a shortcut: a file that names another, and stays one here.
const SHORTCUTS: [&str; 3] = ["lnk", "url", "website"];

/// A file that may be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Surveyed {
    /// The file itself, behind the link if a link was chosen.
    pub at: Location,
    pub facts: Facts,
    /// On another computer.
    pub network: bool,
    /// It has a reparse point that is no link: a file of the cloud, or one Windows keeps in another form.
    pub reparse: bool,
    /// The folder it really is in. None on another computer, and where nobody could tell.
    pub home: Option<Home>,
    /// There is no link on the way to it, and it is read only while that is so.
    pub straight: bool,
}

/// A folder a file was seen in, behind every link on the way there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Home {
    pub at: Location,
    /// Another folder may have its place later on, and that is not this one.
    pub(crate) id: (u64, u128),
}

/// Why a file is not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// Its content is online, all or in part.
    Online(Box<Surveyed>),
    /// It is a link, and this is on another computer.
    Elsewhere(String),
    /// It names something else, and may be read for that.
    Shortcut(Box<Surveyed>),
    Folder(Place),
    /// A disk as a whole.
    Drive(Location),
    Empty(Box<Surveyed>),
    Failed(Reason),
}

/// A folder, behind the link if a link was chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub at: Location,
    pub modified: Option<u64>,
    /// On another computer.
    pub network: bool,
    /// Its list is online only.
    pub online: bool,
}

impl From<u32> for Stop {
    fn from(error: u32) -> Stop {
        Stop::Failed(Reason::of(error))
    }
}

/// Why the file at `at` is not to be had, given Windows' error: a disk that is gone takes its files along, and that is not
/// the same as a file that is gone.
pub(crate) fn why(at: &Location, error: u32) -> Reason {
    let reason = Reason::of(error);
    let gone = || !at.is_share() && win::open_facts(&at.first(0).path()).is_err();
    if reason == Reason::NotFound && gone() {
        Reason::Disconnected
    } else {
        reason
    }
}

/// Looks at the file at `path`. With `fetch` one that is online only is as good as another.
pub fn survey(path: &OsStr, fetch: bool) -> Result<Surveyed, Stop> {
    let chosen = Location::parse(path).ok_or(Stop::Failed(Reason::Unreadable))?;
    if chosen.names().is_empty() {
        // No folder has it in its list.
        return Err(if chosen.is_share() {
            Stop::Folder(place(chosen, Entry::of(win::DIRECTORY, 0)))
        } else {
            Stop::Drive(chosen)
        });
    }
    let mut entry = Windows
        .entry(&chosen)
        .map_err(|e| Stop::Failed(why(&chosen, e)))?;
    let mut at = chosen;
    if entry.is_link() {
        (at, entry) = behind(&at)?;
    }
    if entry.is_folder() {
        return Err(Stop::Folder(place(at, entry)));
    }
    // Before it is opened: some are fetched by that alone.
    if entry.attributes & win::RECALL_ON_OPEN != 0 && !fetch {
        let network = is_network(&at);
        let facts = Facts {
            size: entry.size,
            created: entry.created,
            modified: entry.modified,
            attributes: entry.attributes,
            ..Facts::default()
        };
        return Err(Stop::Online(Box::new(Surveyed {
            at,
            facts,
            network,
            reparse: entry.is_reparse(),
            home: None,
            straight: false,
        })));
    }
    let file = win::open_facts(&at.path()).map_err(|e| Stop::Failed(why(&at, e)))?;
    let network = is_network(&at)
        || win::is_remote(&file)
        || true_location(&file).is_some_and(|at| at.is_share());
    let facts = win::facts(&file, network)?;
    if facts.going {
        return Err(Stop::Failed(Reason::NotFound));
    }
    // It was a file a moment ago.
    if win::is_link_tag(win::tag(&file)) {
        return Err(Stop::Failed(Reason::Unreadable));
    }
    let here = Surveyed {
        at,
        facts,
        network,
        reparse: entry.is_reparse(),
        home: if network { None } else { home(&file, &facts) },
        straight: false,
    };
    if !fetch && (entry.is_online() || win::is_online(facts.attributes)) {
        return Err(Stop::Online(Box::new(here)));
    }
    if facts.size == 0 {
        return Err(Stop::Empty(Box::new(here)));
    }
    if here
        .at
        .extension()
        .is_some_and(|e| SHORTCUTS.contains(&&*e))
    {
        return Err(Stop::Shortcut(Box::new(here)));
    }
    Ok(here)
}

/// What is known of the folder at `at` without its list. One whose list is online is not opened.
fn place(at: Location, entry: Entry) -> Place {
    let opened = (!entry.is_online())
        .then(|| win::open_facts(&at.path()).ok())
        .flatten();
    let network = is_network(&at)
        || opened.as_ref().is_some_and(|folder| {
            win::is_remote(folder) || true_location(folder).is_some_and(|at| at.is_share())
        });
    let facts = opened.and_then(|folder| win::facts(&folder, network).ok());
    let modified = facts.map_or(entry.modified, |f| f.modified);
    Place {
        at,
        modified: Some(modified).filter(|&m| m != 0),
        network,
        online: entry.is_online() || facts.is_some_and(|f| win::is_online(f.attributes)),
    }
}

pub(crate) fn is_network(at: &Location) -> bool {
    match at.root {
        Root::Share { .. } => true,
        Root::Drive(letter) => win::is_network_drive(letter),
        Root::Volume(_) => false,
    }
}

fn true_location(file: &std::os::windows::io::OwnedHandle) -> Option<Location> {
    Location::parse(&win::true_path(file)?)
}

/// The folder an open file is in: the one at that place that has this very file in it.
fn home(file: &std::os::windows::io::OwnedHandle, facts: &Facts) -> Option<Home> {
    let real = real_location(file)?;
    let at = real.folder();
    let folder = beside::open_folder(&at).ok()?;
    let same = win::open_facts_in(&folder, real.name()?).ok()?;
    let same = win::facts(&same, false).ok()?;
    if same.id.is_none() || same.id != facts.id {
        return None;
    }
    let id = win::facts(&folder, false).ok()?.id?;
    Some(Home { at, id })
}

/// Where a file of this computer is, from the root of its volume. By a drive's letter where the volume has no other name.
fn real_location(file: &std::os::windows::io::OwnedHandle) -> Option<Location> {
    let path = win::volume_path(file);
    let real = path.and_then(|path| Location::parse(&path));
    real.or_else(|| true_location(file).filter(|at| !is_network(at)))
}

/// The file behind the link at `link`.
fn behind(link: &Location) -> Result<(Location, Entry), Stop> {
    let target = Windows.target(link)?;
    // A link says where to go from the folder it is really in, which may have been reached through another link.
    let file = win::open_facts(&link.path())?;
    let home = true_location(&file).unwrap_or_else(|| link.clone());
    drop(file);
    follow(&Windows, &home, target)
}

/// Where a link leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Whole(Vec<u16>),
    /// From the folder the link is in.
    FromHere(Vec<u16>),
}

/// What [`follow`] asks of the disk.
pub(crate) trait Disk {
    fn entry(&self, at: &Location) -> Result<Entry, u32>;
    fn target(&self, link: &Location) -> Result<Target, u32>;
    fn is_network(&self, at: &Location) -> bool;
}

struct Windows;

impl Disk for Windows {
    fn entry(&self, at: &Location) -> Result<Entry, u32> {
        let path = at.path();
        match win::entry(&path) {
            // The folder may not be listed, and the file in it be known all the same.
            Err(5) => {
                let file = win::open_facts(&path)?;
                let attributes = win::facts(&file, false)?.attributes;
                let tag = win::tag(&file);
                Ok(Entry::of(attributes, tag))
            }
            entry => entry,
        }
    }

    fn target(&self, link: &Location) -> Result<Target, u32> {
        const CANT_ACCESS_FILE: u32 = 1920;
        let data = win::reparse_data(&win::open_facts(&link.path())?)?;
        read_link(&data).ok_or(CANT_ACCESS_FILE)
    }

    fn is_network(&self, at: &Location) -> bool {
        is_network(at)
    }
}

/// Follows the link that is at `home` and says `target`, one name after another, so that none on the way is one to another
/// computer: Windows itself would go there first and tell afterwards.
pub(crate) fn follow(
    disk: &impl Disk,
    home: &Location,
    target: Target,
) -> Result<(Location, Entry), Stop> {
    // From a share, the links of that share alone: `C:\a` there is no file of this computer's.
    let share = disk.is_network(home).then(|| home.root.clone());
    let mut to = lead(home, &target)?;
    for _ in 0..MAX_LINKS {
        let stays = match &share {
            Some(root) => to.root == *root,
            None => !disk.is_network(&to),
        };
        if !stays {
            return Err(Stop::Elsewhere(to.shown()));
        }
        match first_link(disk, &to)? {
            Ok(entry) => return Ok((to, entry)),
            Err(count) => {
                let link = to.first(count);
                let target = disk.target(&link)?;
                to = lead(&link, &target)?.with(&to.names()[count..]);
            }
        }
    }
    Err(Stop::Failed(Reason::NotFound))
}

/// Looks at each folder on the way and at the file: the file's entry, or how many names lead to the first link.
fn first_link(disk: &impl Disk, to: &Location) -> Result<Result<Entry, usize>, Stop> {
    let mut entry = Entry::of(win::DIRECTORY, 0);
    for count in 1..=to.names().len() {
        if !entry.is_folder() {
            return Err(Stop::Failed(Reason::NotFound));
        }
        entry = disk.entry(&to.first(count))?;
        if entry.is_link() {
            return Ok(Err(count));
        }
    }
    Ok(Ok(entry))
}

pub(crate) fn lead(link: &Location, target: &Target) -> Result<Location, Stop> {
    let text = |t: &[u16]| std::ffi::OsString::from_wide(t);
    match target {
        Target::Whole(t) => Location::parse(&text(t)),
        Target::FromHere(t) => link.folder().from_here(&text(t)),
    }
    // It names nothing that could be there.
    .ok_or(Stop::Failed(Reason::NotFound))
}

/// Reads a reparse point's data as a symbolic link's or a mount point's.
/// <https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/ns-ntifs-_reparse_data_buffer>
pub(crate) fn read_link(data: &[u8]) -> Option<Target> {
    const MOUNT_POINT: u32 = 0xA000_0003;
    const SYMLINK: u32 = 0xA000_000C;
    const RELATIVE: u32 = 1;
    let short = |at: usize| Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?));
    let long = |at: usize| Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?));
    let (names, relative) = match long(0)? {
        MOUNT_POINT => (16, false),
        SYMLINK => (20, long(16)? & RELATIVE != 0),
        _ => return None,
    };
    let (from, length) = (names + usize::from(short(8)?), usize::from(short(10)?));
    let name = data.get(from..from + length)?.as_chunks::<2>().0;
    let name: Vec<u16> = name.iter().map(|&c| u16::from_le_bytes(c)).collect();
    Some(if relative {
        Target::FromHere(name)
    } else {
        Target::Whole(name)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    const LINK: Entry = Entry::of(0x400, 0xA000_000C);
    const FILE: Entry = Entry::of(0x80, 0);

    /// Files and links by path; every other path is a folder. Remembers what it was asked for.
    #[derive(Default)]
    struct Fake {
        files: Vec<&'static str>,
        links: HashMap<&'static str, Target>,
        asked: RefCell<Vec<String>>,
    }

    impl Disk for Fake {
        fn entry(&self, at: &Location) -> Result<Entry, u32> {
            let path = at.shown();
            self.asked.borrow_mut().push(path.clone());
            if self.links.contains_key(&*path) {
                Ok(LINK)
            } else if self.files.contains(&&*path) {
                Ok(FILE)
            } else if path.contains('.') {
                Err(2)
            } else {
                Ok(Entry::of(win::DIRECTORY, 0))
            }
        }

        fn target(&self, link: &Location) -> Result<Target, u32> {
            Ok(self.links[&*link.shown()].clone())
        }

        fn is_network(&self, at: &Location) -> bool {
            // N: is a drive of another computer's.
            at.is_share() || at.root == Root::Drive('N')
        }
    }

    fn whole(to: &str) -> Target {
        Target::Whole(to.encode_utf16().collect())
    }

    fn from_here(to: &str) -> Target {
        Target::FromHere(to.encode_utf16().collect())
    }

    fn go(disk: &Fake, home: &str, target: Target) -> Result<String, Stop> {
        let home = Location::parse(OsStr::new(home)).unwrap();
        follow(disk, &home, target).map(|(at, _)| at.shown())
    }

    #[test]
    fn a_link_leads_to_its_file_here() {
        let disk = Fake {
            files: vec![r"C:\b\f.txt", r"D:\f.txt"],
            links: HashMap::from([
                (r"C:\b\two.txt", from_here("f.txt")),
                (r"C:\folder", whole(r"\??\C:\b")),
            ]),
            ..Fake::default()
        };
        for (target, file) in [
            (whole(r"\??\C:\b\f.txt"), r"C:\b\f.txt"),
            (whole(r"\??\D:\f.txt"), r"D:\f.txt"),
            (from_here(r"..\b\f.txt"), r"C:\b\f.txt"),
            (from_here(r"\b\two.txt"), r"C:\b\f.txt"),
            (whole(r"\??\C:\folder\two.txt"), r"C:\b\f.txt"),
        ] {
            assert_eq!(go(&disk, r"C:\a\link", target), Ok(file.into()));
        }
    }

    #[test]
    fn nothing_on_another_computer_is_asked_for() {
        let disk = Fake {
            links: HashMap::from([
                (r"C:\b\on.txt", whole(r"\??\UNC\server\share\f.txt")),
                (r"C:\far", whole(r"\??\UNC\server\share")),
            ]),
            ..Fake::default()
        };
        for (target, shown) in [
            (
                whole(r"\??\UNC\server\share\f.txt"),
                r"\\server\share\f.txt",
            ),
            (whole(r"\??\N:\f.txt"), r"N:\f.txt"),
            (whole(r"\??\C:\b\on.txt"), r"\\server\share\f.txt"),
            // A folder on the way does it as well.
            (
                whole(r"\??\C:\far\deep\f.txt"),
                r"\\server\share\deep\f.txt",
            ),
        ] {
            assert_eq!(
                go(&disk, r"C:\a\link", target),
                Err(Stop::Elsewhere(shown.into()))
            );
        }
        let asked = disk.asked.borrow();
        assert!(asked.iter().all(|p| p.starts_with(r"C:\")), "{asked:?}");
    }

    #[test]
    fn a_link_on_a_share_leads_to_that_share_alone() {
        let disk = Fake {
            files: vec![r"\\server\share\f.txt", r"C:\f.txt"],
            ..Fake::default()
        };
        let home = r"\\server\share\a\link";
        assert_eq!(
            go(&disk, home, from_here(r"..\f.txt")),
            Ok(r"\\server\share\f.txt".into())
        );
        for (target, shown) in [
            (whole(r"\??\C:\f.txt"), r"C:\f.txt"),
            (whole(r"\??\UNC\other\share\f.txt"), r"\\other\share\f.txt"),
        ] {
            assert_eq!(go(&disk, home, target), Err(Stop::Elsewhere(shown.into())));
        }
    }

    #[test]
    fn links_to_nothing_and_in_circles_are_files_not_found() {
        let disk = Fake {
            files: vec![r"C:\f.txt"],
            links: HashMap::from([
                (r"C:\one", from_here("two")),
                (r"C:\two", from_here("one")),
                // Longer with every turn.
                (r"C:\deep", from_here(r"deep\deep")),
            ]),
            ..Fake::default()
        };
        for target in ["none.txt", "one", "deep", r"f.txt\under", "bad:name"] {
            assert_eq!(
                go(&disk, r"C:\link", from_here(target)),
                Err(Stop::Failed(Reason::NotFound)),
                "{target}"
            );
        }
        for target in [r"\??\pipe\x", "", r"\??\GLOBALROOT\Device\Null"] {
            assert_eq!(
                go(&disk, r"C:\link", whole(target)),
                Err(Stop::Failed(Reason::NotFound))
            );
        }
    }

    #[test]
    fn a_links_data_is_read_within_its_bounds() {
        let name: Vec<u8> = "..\\b".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let data = |tag: u32, flags: Option<u32>, from: u16, length: u16| {
            let mut data = tag.to_le_bytes().to_vec();
            data.extend([0; 4]);
            data.extend(from.to_le_bytes());
            data.extend(length.to_le_bytes());
            data.extend([0; 4]);
            data.extend(flags.into_iter().flat_map(u32::to_le_bytes));
            data.extend(&name);
            data
        };
        let symlink = data(0xA000_000C, Some(1), 0, 8);
        assert_eq!(read_link(&symlink), Some(from_here(r"..\b")));
        assert_eq!(
            read_link(&data(0xA000_000C, Some(0), 6, 2)),
            Some(whole("b"))
        );
        assert_eq!(
            read_link(&data(0xA000_0003, None, 0, 8)),
            Some(whole(r"..\b"))
        );
        assert_eq!(read_link(&data(0xA000_001D, None, 0, 8)), None);
        assert_eq!(read_link(&data(0xA000_000C, Some(0), 2, 8)), None);
        for cut in 0..symlink.len() {
            assert_eq!(read_link(&symlink[..cut]), None, "{cut}");
        }
    }

    #[test]
    fn what_is_online_is_told_by_any_of_three_marks() {
        for mark in [0x1000, 0x4_0000, 0x40_0000] {
            assert!(win::is_online(0x20 | mark));
        }
        assert!(!win::is_online(0x20 | 0x400 | 0x200));
    }
}

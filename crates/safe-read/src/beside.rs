//! A file that the chosen one names, such as a picture in a text. Whoever wrote the text says which, and the person did not
//! choose it: it is read only if it really is in the folder the chosen file really is in, or below.
//!
//! Windows is never left to follow a link. Each name is opened from the folder before it, which is held open, and a link is
//! opened as what it is, a symbolic link and a mount point (or junction) alike. Where it leads is read here and gone to in
//! the same way, from the root of that disk on. Another computer is not gone to at all. What counts in the end is whether
//! the way led through the chosen file's folder, by the number of the folder and not by its name.
//!
//! What is found is read from that folder on, with no link gone through, each time it is opened ([`Surveyed::straight`]):
//! what somebody puts in its place meanwhile is not read, wherever that leads.

use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::os::windows::io::OwnedHandle;

use crate::location::{own_name, Location, Root};
use crate::reason::Reason;
use crate::survey::{self, Surveyed};
use crate::win::{self, Entry, Opened};

/// Why such a file is not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The chosen file is on another computer: nothing else is read there.
    Network,
    /// It is not in the folder, or that is not a name a file may be asked for by. Nothing is said of what is there.
    NotAllowed,
    /// Its content is online only.
    Online,
    Failed(Reason),
}

/// Looks for the file that is to be found by these `names` from the folder of `chosen` on, one for each folder on the way
/// and its own. Nothing of it is read.
pub fn find(chosen: &Surveyed, names: &[&str]) -> Result<Surveyed, Refused> {
    if chosen.network {
        return Err(Refused::Network);
    }
    let names: Option<VecDeque<_>> = names.iter().map(|name| own_name(name)).collect();
    let names = names.filter(|n| !n.is_empty());
    let names = names.ok_or(Refused::NotAllowed)?;
    let home = chosen.home.as_ref();
    let survey::Home { at: home, id } = home.ok_or(Refused::Failed(Reason::Unreadable))?;
    let failed = |error| Refused::Failed(survey::why(home, error));

    let folder = open_folder(home).map_err(failed)?;
    let about = win::facts(&folder, false).map_err(failed)?;
    if about.id != Some(*id) {
        // Another one has its place.
        return Err(Refused::Failed(Reason::NotFound));
    }
    if win::is_online(about.attributes) {
        return Err(Refused::Online);
    }
    let start = Step {
        folder,
        at: home.clone(),
        below: Some(Vec::new()),
    };
    let mut step = start;
    let mut left = names;
    let mut links = 0;
    while let Some(name) = left.pop_front() {
        // Of what is elsewhere nobody learns more than that.
        let is_below = step.below.is_some();
        let refuse = |why| if is_below { why } else { Refused::NotAllowed };
        let failed = |error| refuse(failed(error));

        let entry = match win::entry_in(&step.folder, &name) {
            Ok(entry) => Some(entry),
            // The folder may not be listed, and what is in it be known all the same.
            Err(5) => None,
            Err(error) => return Err(failed(error)),
        };
        // Before it is opened: some are fetched by that alone.
        if entry.is_some_and(|e| e.is_online() && !e.is_link()) {
            return Err(refuse(Refused::Online));
        }
        let opened = if entry.is_some_and(Entry::is_folder) {
            win::open_folder_in(&step.folder, &name)
        } else {
            win::open_facts_in(&step.folder, &name)
        };
        let opened = opened.map_err(failed)?;
        let facts = win::facts(&opened, false).map_err(failed)?;
        let tag = win::tag(&opened);
        if win::is_link_tag(tag) {
            links += 1;
            if links > survey::MAX_LINKS {
                return Err(refuse(Refused::Failed(Reason::NotFound)));
            }
            let to = target(&opened, step.at.with(&[name])).ok_or(Refused::NotAllowed)?;
            for name in to.names().iter().rev() {
                left.push_front(name.clone());
            }
            step = from_root(&to, *id).ok_or(Refused::NotAllowed)?;
            continue;
        }
        if win::is_online(facts.attributes) {
            return Err(refuse(Refused::Online));
        }
        let is_folder = Entry::of(facts.attributes, tag).is_folder();
        // A folder is no file, and there is nothing in a file.
        if facts.going || is_folder == left.is_empty() {
            return Err(refuse(Refused::Failed(Reason::NotFound)));
        }
        let mut below = step.below;
        if let Some(below) = &mut below {
            below.push(name.clone());
        }
        if !is_folder {
            let below = below.ok_or(Refused::NotAllowed)?;
            return Ok(Surveyed {
                at: home.clone().with(&below),
                home: None,
                facts,
                network: false,
                reparse: tag != 0,
                straight: true,
            });
        }
        if facts.id == Some(*id) {
            below = Some(Vec::new());
        }
        step = Step {
            folder: opened,
            at: step.at.with(&[name]),
            below,
        };
    }
    Err(Refused::NotAllowed)
}

/// How far the way has led.
struct Step {
    folder: OwnedHandle,
    at: Location,
    /// The names that lead there from the chosen file's folder on, if it led through that.
    below: Option<Vec<OsString>>,
}

/// The root that `to` begins at. None if it is another computer's, which is not asked anything.
fn from_root(to: &Location, home: (u64, u128)) -> Option<Step> {
    if survey::is_network(to) {
        return None;
    }
    let at = to.first(0);
    let folder = win::open_root(&at.path()).ok()?;
    if win::is_remote(&folder) {
        return None;
    }
    let id = win::facts(&folder, false).ok()?.id;
    Some(Step {
        below: (id == Some(home)).then(Vec::new),
        folder,
        at,
    })
}

/// Where the open link leads that is at `link`.
fn target(opened: &OwnedHandle, link: Location) -> Option<Location> {
    let data = win::reparse_data(opened).ok()?;
    let mut to = survey::lead(&link, &survey::read_link(&data)?).ok()?;
    // A folder that is called a drive (`subst`) may have links on the way to it like any other.
    for _ in 0..26 {
        let Root::Drive(letter) = to.root else {
            break;
        };
        let folder = win::stands_for(letter).filter(|to| to.starts_with(r"\??\"));
        let Some(folder) = folder else {
            break;
        };
        to = Location::parse(OsStr::new(&folder))?.with(to.names());
    }
    Some(to)
}

/// With no link gone through on the way.
pub(crate) fn open_folder(at: &Location) -> Result<OwnedHandle, u32> {
    let root = win::open_root(&at.first(0).path())?;
    if at.names().is_empty() {
        return Ok(root);
    }
    win::open_folder_in(&root, &at.from_root())
}

/// Opens the file at `at` to read from it, with no link gone through on the way.
pub(crate) fn open(at: &Location, guarded: bool) -> Result<Opened, u32> {
    let root = win::open_root(&at.first(0).path())?;
    win::open_to_read_in(&root, &at.from_root(), guarded)
}

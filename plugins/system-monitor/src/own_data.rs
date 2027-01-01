//! All of the person's data, for the one time it is deleted: as the program is removed and they chose that (SM-REQ-133). Only
//! files of the names this program gives go. Whatever else somebody put there stays, and the folder with it. Nothing is
//! deleted by a way that leads to another folder: what is there is not known to be this program's.

use std::time::Duration;

use crate::diagnostics::{self, Log};
use crate::disk::Folder;
use crate::history::{self, shelf};
use crate::originals::KEPT;
use crate::settings::store;
use crate::startup::records;
use crate::{frame, running};

/// Another program has a file for a moment, such as one that looks for viruses.
const TRIES: u32 = 5;

/// What is still there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Left {
    /// By the path from the folder on. The folder itself has none.
    pub names: Vec<String>,
    /// Some folder of them was not looked into, or not to its end. More may be there.
    pub is_unsure: bool,
}

impl Left {
    pub fn is_empty(&self) -> bool {
        self.names.is_empty() && !self.is_unsure
    }
}

/// What is still there then.
pub fn delete(folder: &Folder) -> Left {
    for n in 1.. {
        delete_once(folder);
        let left = left(folder);
        if left.is_empty() || n == TRIES {
            return left;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    unreachable!("the last try returns")
}

fn is_own(name: &str) -> bool {
    let own = [store::FILE, store::PREVIOUS, frame::FILE, records::FILE];
    own.contains(&name) || running::is_mark(name)
}

/// Whatever does not go is found afterwards, by looking. The folder stays the one that was looked at until all is done.
fn delete_once(folder: &Folder) {
    let Ok(Some(held)) = folder.held() else {
        return;
    };
    let mut names = held.names().unwrap_or_default();
    names.retain(|n| is_own(n));
    names.extend(held.left_over(is_own).unwrap_or_default());
    for name in names {
        let _ = held.remove(&name);
    }
    let (kept, log) = (held.inner(KEPT), held.inner(diagnostics::FOLDER));
    let history = held.inner(history::FOLDER);
    let _ = shelf::empty(&history);
    let _ = shelf::Aside(&held).clear();
    let _ = store::originals(&held).clear();
    let _ = records::originals(&held).clear();
    let _ = Log::new(log.clone()).clear();
    for inner in [kept, log, history] {
        let _ = inner.remove_empty();
    }
    drop(held);
    let _ = folder.remove_empty();
}

/// None when there is no such folder.
fn everything(folder: &Folder) -> std::io::Result<Option<Vec<String>>> {
    match folder.held()? {
        Some(held) => held.everything(),
        None => Ok(None),
    }
}

/// Whether this program makes a folder of that name there, so that what is in it is told of by its own name.
fn is_own_folder(name: &str) -> bool {
    let aside = |n| shelf::Aside::number(n).is_some();
    [KEPT, diagnostics::FOLDER, history::FOLDER].contains(&name)
        || name
            .strip_prefix(KEPT)
            .and_then(|n| n.strip_prefix('\\'))
            .is_some_and(aside)
}

/// `name` is the path of it from the folder of all data on.
fn look_at(it: &Folder, name: String, left: &mut Left) {
    // Of a way to somewhere else it is not asked what is there.
    let is_file = || std::fs::symlink_metadata(it.path()).is_ok_and(|of| of.is_file());
    if !is_own_folder(&name) || is_file() {
        left.names.push(name);
        return;
    }
    match everything(it) {
        Ok(None) => {}
        Ok(Some(all)) if !all.is_empty() => {
            for inner in all {
                look_at(&it.inner(&inner), format!(r"{name}\{inner}"), left);
            }
        }
        // Nothing that is in it says why it is there.
        Ok(_) => left.names.push(name),
        _ => {
            left.names.push(name);
            left.is_unsure = true;
        }
    }
}

fn left(folder: &Folder) -> Left {
    let mut left = Left::default();
    let all = match everything(folder) {
        Ok(None) => return left,
        Ok(Some(all)) => all,
        _ => {
            left.names.push(String::new());
            left.is_unsure = true;
            return left;
        }
    };
    for name in all {
        look_at(&folder.inner(&name), name, &mut left);
    }
    // The same goes for the folder itself.
    if left.names.is_empty() {
        left.names.push(String::new());
    }
    left.names.sort();
    left
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::disk::tests::{leads, Temp};
    use crate::disk::Step;

    fn fill(folder: &Path) {
        for inner in [
            KEPT,
            r"kept\history-000002",
            diagnostics::FOLDER,
            history::FOLDER,
        ] {
            std::fs::create_dir_all(folder.join(inner)).unwrap();
        }
        for name in [
            "settings.json",
            "settings.previous.json",
            "window.json",
            "startup.json",
            "startup.json.12.tmp",
            "running-7-7.txt",
            r"kept\settings-000001.json",
            r"kept\startup-000004.json",
            r"kept\startup-000005.json.9.tmp",
            r"log\log-000001.txt",
            r"history\minutes-0000000060.bin",
            r"history\minutes-0000000060.bin.7.tmp",
            r"kept\history-000002\minutes-0000000000.bin",
        ] {
            std::fs::write(folder.join(name), "x").unwrap();
        }
    }

    #[test]
    fn all_of_it_goes_and_the_folder_too() {
        let temp = Temp::new();
        let folder = temp.0.join("data");
        fill(&folder);
        assert!(delete(&Folder::new(&folder)).is_empty());
        assert!(!folder.exists() && temp.0.exists());
        assert!(delete(&Folder::new(&folder)).is_empty(), "nothing is there");
    }

    #[test]
    fn what_is_not_its_own_stays_and_is_told_of() {
        let temp = Temp::new();
        let folder = temp.0.join("data");
        fill(&folder);
        let others = [
            "notes.txt",
            "settings.json.bak",
            r"kept\diary.txt",
            r"kept\settings-1.json",
            r"kept\settings-0000001.json",
            r"kept\startup-+00001.json",
            r"log\log-1.zip",
            r"log\log-2.txt",
            "running-07-7.txt",
            "startup.json.00012.tmp",
            r"kept\startup-000005.json.09.tmp",
            r"history\minutes-60.bin",
            r"kept\history-000002\notes.txt",
        ];
        for name in others {
            std::fs::write(folder.join(name), "x").unwrap();
        }
        std::fs::create_dir(folder.join("photos")).unwrap();
        let left = delete(&Folder::new(&folder));
        let mut expected: Vec<_> = others.map(str::to_owned).into();
        expected.push("photos".into());
        expected.sort();
        assert_eq!(left.names, expected);
        assert!(!left.is_unsure);
    }

    /// Where the way goes, a file may have the very name this program gives.
    #[test]
    fn nothing_goes_by_a_way_that_leads_elsewhere() {
        for inner in [
            KEPT,
            diagnostics::FOLDER,
            history::FOLDER,
            r"kept\history-000002",
            "",
        ] {
            let temp = Temp::new();
            let (folder, other) = (temp.0.join("data"), temp.0.join("other"));
            fill(&folder);
            fill(&other);
            let (way, to) = match inner {
                "" => (folder.clone(), other.clone()),
                _ => (folder.join(inner), other.join(inner)),
            };
            std::fs::remove_dir_all(&way).unwrap();
            leads(&way, &to);
            let there = || Folder::new(&to).everything().unwrap().unwrap();
            let before = there();
            let left = delete(&Folder::new(&folder));
            let expected = Left {
                names: vec![inner.into()],
                is_unsure: true,
            };
            assert_eq!(left, expected);
            assert_eq!(there(), before);
            std::fs::remove_dir(&way).unwrap();
        }
    }

    #[test]
    fn a_folder_that_cannot_be_looked_through_is_told_of() {
        let temp = Temp::new();
        let folder = temp.0.join("data");
        fill(&folder);
        let fault =
            |step, _: &str| (step == Step::List).then(|| std::io::Error::from_raw_os_error(5));
        let left = delete(&Folder::with_fault(&folder, fault));
        assert_eq!((left.names, left.is_unsure), (vec![String::new()], true));
    }

    #[test]
    fn what_cannot_be_deleted_is_told_of_and_the_rest_goes() {
        let temp = Temp::new();
        let folder = temp.0.join("data");
        fill(&folder);
        let fault = |step, name: &str| {
            let is_it = step == Step::Write && name == "window.json";
            is_it.then(|| std::io::Error::from_raw_os_error(5))
        };
        let left = delete(&Folder::with_fault(&folder, fault));
        assert_eq!(
            (&left.names[..], left.is_unsure),
            (&["window.json".into()][..], false)
        );
    }
}

//! All of the person's data, for the one time it is deleted: as the program is removed and they chose that. Only
//! files of the names this program gives go. Whatever else somebody put there stays, and the folder with it. Nothing is
//! deleted by a way that leads to another folder: what is there is not known to be this program's.

use std::time::Duration;

use crate::diagnostics;
use crate::disk::Folder;
use crate::stats::place;
use crate::{frame, store};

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
    store::is_own(name) || name == frame::FILE || name == place::LOCK
}

/// What is in a folder of that name in the folder of all data, when it is one of this program's.
fn files_of(folder: &str) -> Option<fn(&str) -> bool> {
    match folder {
        diagnostics::FOLDER => Some(diagnostics::is_own),
        _ => place::files_of(folder),
    }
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
    for name in held.everything().ok().flatten().unwrap_or_default() {
        let Some(is_own) = files_of(&name) else {
            continue;
        };
        let inner = held.inner(&name);
        if let Ok(Some(held)) = inner.held() {
            held.sweep(is_own);
            let names = held.names().unwrap_or_default();
            for name in names.iter().filter(|n| is_own(n)) {
                let _ = held.remove(name);
            }
        }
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

/// `name` is the path of it from the folder of all data on.
fn look_at(it: &Folder, name: String, left: &mut Left) {
    // Of a way to somewhere else it is not asked what is there.
    let is_file = || std::fs::symlink_metadata(it.path()).is_ok_and(|of| of.is_file());
    if files_of(&name).is_none() || is_file() {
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
        for inner in ["log", "stats", "stats-next", "copies", "kept-2"] {
            std::fs::create_dir_all(folder.join(inner)).unwrap();
        }
        for name in [
            "state.json",
            "settings.json",
            "run.json",
            "window.json",
            "unread-1-state.json",
            "run.json.12.tmp",
            r"log\log-000001.txt",
            r"stats\index.dat",
            r"stats\days-2027-01.7.dat",
            r"stats\index.dat.12.tmp",
            r"stats-next\recent.1.dat",
            r"copies\copy-3.dat",
            r"copies\copy-4.dat.12.tmp",
            r"kept-2\keys-2027-01.7.dat",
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
            "unread-01-state.json",
            "unread-1-notes.txt",
            "run.json.00012.tmp",
            r"log\log-1.zip",
            r"log\log-2.txt",
            r"stats\notes.txt",
            r"copies\index.dat",
            r"kept-2\copy-3.dat",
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
        for inner in [diagnostics::FOLDER, place::STATS, place::COPIES, ""] {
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
            let is_it = step == Step::Remove && name == "window.json";
            is_it.then(|| std::io::Error::from_raw_os_error(5))
        };
        let left = delete(&Folder::with_fault(&folder, fault));
        assert_eq!(
            (&left.names[..], left.is_unsure),
            (&["window.json".into()][..], false)
        );
    }
}

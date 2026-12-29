//! All of the person's data, for the one time it is deleted: as the program is removed and they chose that (SM-REQ-133). Only
//! files of the names this program gives go. Whatever else somebody put there stays, and the folder with it.

use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

use crate::diagnostics::{self, Log};
use crate::disk::Folder;
use crate::originals::KEPT;
use crate::settings::store;
use crate::startup::records;
use crate::{frame, running};

/// Another program has a file for a moment, such as one that looks for viruses.
const TRIES: u32 = 5;

/// What is still there then, by the path from the folder on.
pub fn delete(folder: &Folder) -> Vec<String> {
    for n in 1.. {
        delete_once(folder);
        let left = left(folder.path());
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

/// Whatever does not go is found afterwards, by looking.
fn delete_once(folder: &Folder) {
    let mut names = folder.names().unwrap_or_default();
    names.retain(|n| is_own(n));
    names.extend(folder.left_over(is_own).unwrap_or_default());
    for name in names {
        let _ = folder.remove(&name);
    }
    let _ = store::originals(folder).clear();
    let _ = records::originals(folder).clear();
    let _ = Log::new(folder.inner(diagnostics::FOLDER)).clear();
    // Only one that is empty goes.
    for name in [KEPT, diagnostics::FOLDER] {
        let _ = std::fs::remove_dir(folder.path().join(name));
    }
    let _ = std::fs::remove_dir(folder.path());
}

fn left(folder: &Path) -> Vec<String> {
    let mut all = Vec::new();
    let mut look = |inner: &str| {
        let entries = match std::fs::read_dir(folder.join(inner)) {
            Ok(entries) => entries.flatten(),
            Err(e) if e.kind() == ErrorKind::NotFound => return,
            Err(_) => return all.push(inner.to_owned()),
        };
        let names = entries.map(|e| e.file_name().to_string_lossy().into_owned());
        let before = all.len();
        for name in names {
            let is_looked_into = inner.is_empty() && [KEPT, diagnostics::FOLDER].contains(&&*name);
            if !is_looked_into {
                all.push(Path::new(inner).join(name).to_string_lossy().into_owned());
            }
        }
        // The folder itself, when nothing that is in it says why.
        if all.len() == before {
            all.push(inner.to_owned());
        }
    };
    for inner in [KEPT, diagnostics::FOLDER, ""] {
        look(inner);
    }
    if all.len() > 1 {
        all.retain(|n| !n.is_empty());
    }
    all.sort();
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::tests::Temp;
    use crate::disk::Step;

    fn fill(folder: &Path) {
        for inner in [KEPT, diagnostics::FOLDER] {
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
            r"log\log-1.zip",
        ];
        for name in others {
            std::fs::write(folder.join(name), "x").unwrap();
        }
        std::fs::create_dir(folder.join("photos")).unwrap();
        let left = delete(&Folder::new(&folder));
        let mut expected: Vec<_> = others.map(str::to_owned).into();
        expected.push("photos".into());
        expected.sort();
        assert_eq!(left, expected);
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
        assert_eq!(left, ["window.json"]);
    }
}

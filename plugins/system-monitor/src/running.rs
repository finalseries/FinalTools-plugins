//! Whether the program ended as it should the last time (SM-REQ-113). Each process leaves a mark while it runs and takes
//! it away as it ends. When FinalTools is gone from one moment to the next, Windows ends this program with it, without a
//! word: so it is the mark that is left which tells, not one that is made at the end.

use crate::disk::{Content, Folder};

/// A process, whatever number it has: a number is used again, the time it began is not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Process {
    pub id: u32,
    pub began: u64,
}

pub const PREFIX: &str = "running-";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Before {
    Well,
    Badly,
    /// And the FinalTools of then is not there any more: it may have been that, or the computer.
    BadlyWithHost,
}

fn name(process: Process) -> String {
    format!("{PREFIX}{}-{}.txt", process.id, process.began)
}

/// Only of a name that [`name`] gives.
fn parse(file: &str) -> Option<Process> {
    let (id, began) = file
        .strip_prefix(PREFIX)?
        .strip_suffix(".txt")?
        .split_once('-')?;
    let process = Process {
        id: id.parse().ok()?,
        began: began.parse().ok()?,
    };
    (name(process) == file).then_some(process)
}

/// Whether a file is such a mark, by its name.
pub fn is_mark(name: &str) -> bool {
    parse(name).is_some()
}

/// Reads what is left of others, and takes it away. The mark of one that runs, of the same person's in another session,
/// stays.
pub fn look(folder: &Folder, runs: impl Fn(Process) -> bool) -> Before {
    let mut before = Before::Well;
    for file in folder.names().unwrap_or_default() {
        if parse(&file).is_none_or(&runs) {
            continue;
        }
        let host = match folder.read(&file, 100) {
            Ok(Content::Bytes(bytes)) => String::from_utf8(bytes).ok(),
            _ => None,
        };
        let host = host.and_then(|h| {
            let (id, began) = h.split_once(' ')?;
            Some(Process {
                id: id.parse().ok()?,
                began: began.parse().ok()?,
            })
        });
        // One that cannot be taken away would be told of again at each start.
        if folder.remove(&file).is_ok() {
            let alone = host.is_some_and(&runs);
            before = match (before, alone) {
                (Before::BadlyWithHost, _) | (_, false) => Before::BadlyWithHost,
                _ => Before::Badly,
            };
        }
    }
    before
}

pub fn mark(folder: &Folder, own: Process, host: Option<Process>) -> std::io::Result<()> {
    let host = host.map_or(String::new(), |h| format!("{} {}", h.id, h.began));
    folder.write_lightly(&name(own), host.as_bytes())
}

pub fn unmark(folder: &Folder, own: Process) -> std::io::Result<()> {
    folder.remove(&name(own))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::tests::Temp;

    fn process(id: u32) -> Process {
        Process { id, began: 5 }
    }

    #[test]
    fn a_mark_that_is_left_is_told_once() {
        let temp = Temp::new();
        let folder = Folder::new(&temp.0);
        assert_eq!(look(&folder, |_| false), Before::Well);
        mark(&folder, process(1), Some(process(9))).unwrap();
        assert_eq!(look(&folder, |p| p.id == 9), Before::Badly);
        assert_eq!(look(&folder, |p| p.id == 9), Before::Well);
        mark(&folder, process(1), Some(process(9))).unwrap();
        assert_eq!(look(&folder, |_| false), Before::BadlyWithHost);
    }

    #[test]
    fn one_that_was_taken_away_is_not_told() {
        let temp = Temp::new();
        let folder = Folder::new(&temp.0);
        mark(&folder, process(1), None).unwrap();
        unmark(&folder, process(1)).unwrap();
        unmark(&folder, process(1)).unwrap();
        assert_eq!(look(&folder, |_| false), Before::Well);
    }

    #[test]
    fn that_of_another_session_stays() {
        let temp = Temp::new();
        let folder = Folder::new(&temp.0);
        mark(&folder, process(1), None).unwrap();
        assert_eq!(look(&folder, |p| p == process(1)), Before::Well);
        // The number is used again by something else.
        let other = Process { id: 1, began: 6 };
        assert_ne!(look(&folder, |p| p == other), Before::Well);
    }
}

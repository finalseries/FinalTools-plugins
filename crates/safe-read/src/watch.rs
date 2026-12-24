//! Looks after a file whose content is shown: whether it is still there and as it was. It is not held for that, only looked
//! at now and then.

use std::ffi::OsString;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::session::Look;
use crate::source::{differs, same_file};
use crate::win::{self, Facts};
use crate::worker::Mark;

/// Twice within the two seconds a change here may take to be told.
const HERE: Duration = Duration::from_millis(800);
/// Three times within the ten of another computer's.
const AWAY: Duration = Duration::from_secs(3);

/// Ends when it is dropped, or as soon as Windows gives an answer that is on its way.
pub(crate) struct Watch(Arc<AtomicBool>, std::thread::Thread);

impl Watch {
    pub fn start(
        path: OsString,
        mark: Mark,
        tell: impl Fn(Look) + Send + 'static,
    ) -> std::io::Result<Watch> {
        let ended = Arc::new(AtomicBool::new(false));
        let over = ended.clone();
        let every = if mark.network { AWAY } else { HERE };
        let thread = std::thread::Builder::new()
            .name("watch".into())
            .spawn(move || {
                while !over.load(Ordering::Acquire) {
                    tell(look(&path, &mark));
                    std::thread::park_timeout(every);
                }
            })?;
        Ok(Watch(ended, thread.thread().clone()))
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
        self.1.unpark();
    }
}

/// Of a file that is not to be opened: by what its folder says. Where that is not the same it may still be the same file,
/// but nobody can tell, and to look again costs the person nothing.
fn by_entry(entry: &win::Entry, mark: &Mark) -> Look {
    let same =
        (entry.size, entry.created, entry.modified) == (mark.size, mark.created, mark.modified);
    if same {
        Look::Same
    } else {
        Look::Changed
    }
}

fn look(path: &std::ffi::OsStr, mark: &Mark) -> Look {
    // Opened for its attributes alone, which fetches nothing, but where the folder says that it would.
    match win::entry(path) {
        Ok(entry) if entry.attributes & win::RECALL_ON_OPEN != 0 => return by_entry(&entry, mark),
        Ok(_) | Err(5) => {}
        Err(_) => return Look::Gone,
    }
    let now = win::open_facts(path).and_then(|file| win::facts(&file, mark.network));
    let was = Facts {
        id: mark.id,
        size: mark.size,
        created: mark.created,
        modified: mark.modified,
        ..Facts::default()
    };
    match now {
        Ok(now) if now.going => Look::Gone,
        Ok(now) if same_file(&was, &now) && !differs(&was, &now) => Look::Same,
        Ok(_) => Look::Changed,
        // Locked, or not for this person any more: it is there, and more is not known.
        Err(5 | 32) => Look::Same,
        Err(_) => Look::Gone,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_file_that_would_be_fetched_is_not_taken_for_the_one_shown() {
        let folder = crate::testing::Folder::new();
        let path = folder.0.join("a");
        std::fs::write(&path, b"one").unwrap();
        let path = path.as_os_str();
        let facts = win::facts(&win::open_facts(path).unwrap(), false).unwrap();
        let mark = Mark {
            size: facts.size,
            created: facts.created,
            modified: facts.modified,
            ..Mark::default()
        };
        let entry = win::entry(path).unwrap();
        assert_eq!(by_entry(&entry, &mark), Look::Same);
        for other in [
            Mark { size: 4, ..mark },
            Mark { created: 1, ..mark },
            Mark {
                modified: 1,
                ..mark
            },
        ] {
            assert_eq!(by_entry(&entry, &other), Look::Changed);
        }
    }
}

//! The window's part. What was told is kept for all who ask about a process: it is of that one and stays so.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use super::wire::read;
use super::{Facts, Whose, PIPE};
use crate::ear::{open_service, Ear, Ends};
use crate::metrics::identity::Identity;
use crate::metrics::sys::list;

/// With more, only those that are still there are kept. There are seldom a thousand.
const MANY: usize = 1 << 14;

static ALL: LazyLock<Mutex<HashMap<Whose, Facts>>> = LazyLock::new(Mutex::default);

fn all() -> MutexGuard<'static, HashMap<Whose, Facts>> {
    ALL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// None when nothing was told of it.
pub fn of(id: &Identity) -> Option<Facts> {
    all().get(&(id.pid, id.created?)).cloned()
}

/// As if the service had said it.
#[cfg(test)]
pub fn give(id: &Identity, of: Facts) {
    all().insert((id.pid, id.created.unwrap()), of);
}

/// As long as it is kept. What was told before stays.
pub struct Listening {
    _ear: Ear,
}

impl Listening {
    pub fn begin() -> Listening {
        let ear = Ear::begin(
            || open_service(PIPE),
            |pipe, ends| {
                if let Ok(pipe) = pipe {
                    hear(pipe, ends, &mut |new| {
                        keep(&mut all(), new, MANY, || {
                            let all = list::processes().ok()?.0;
                            Some(all.iter().map(|p| (p.pid, p.created)).collect())
                        });
                    });
                }
            },
        );
        Listening { _ear: ear }
    }
}

/// Each is told once, so nothing is forgotten of one that is still there.
fn keep(
    all: &mut HashMap<Whose, Facts>,
    new: Vec<(Whose, Facts)>,
    many: usize,
    there: impl FnOnce() -> Option<HashSet<Whose>>,
) {
    if !new.is_empty() && all.len() + new.len() > many {
        if let Some(there) = there() {
            all.retain(|whose, _| there.contains(whose));
        }
    }
    all.extend(new);
}

fn hear(mut pipe: impl Read, ends: &Ends, keep: &mut dyn FnMut(Vec<(Whose, Facts)>)) {
    while !ends.is() {
        match read(&mut pipe) {
            Ok(new) => keep(new),
            // It has ended, or is of another version.
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::service;
    use super::*;
    use crate::ear::{open, Pipe};
    use crate::source::Lack;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    #[test]
    fn only_what_has_ended_is_forgotten() {
        let facts = |n: u32| ((n, 1), Facts::lacking(Lack::Denied));
        let mut all: HashMap<_, _> = (0..4).map(facts).collect();
        let there = || Some(HashSet::from([(1, 1), (3, 1), (4, 1)]));
        // Nothing new, or room for it.
        keep(&mut all, Vec::new(), 2, || panic!("asked"));
        keep(&mut all, vec![facts(4)], 5, || panic!("asked"));
        assert_eq!(all.len(), 5);
        // It is not known who is there: then all stay.
        keep(&mut all, vec![facts(5)], 5, || None);
        assert_eq!(all.len(), 6);
        keep(&mut all, vec![facts(6)], 5, there);
        let mut left: Vec<_> = all.keys().map(|(pid, _)| *pid).collect();
        left.sort_unstable();
        assert_eq!(left, [1, 3, 4, 6]);
    }

    /// Both parts in one process, with no rights but those the test has: of itself it is told all.
    #[test]
    fn each_is_told_once() {
        let own = std::process::id();
        let pipe = format!(r"\\.\pipe\FinalTools.Facts.Test.{own}");
        let listeners = Arc::new(AtomicUsize::new(0));
        service::listen(&pipe, "D:P(A;;GA;;;WD)", listeners).unwrap();
        for _ in 0..2 {
            let (ends, mut times) = (Ends::new().unwrap(), 0);
            let pipe = Pipe::new(open(&pipe, own).unwrap(), ends.clone()).unwrap();
            let mut told = HashMap::new();
            hear(pipe, &ends, &mut |new| {
                times += 1;
                if times == 3 {
                    ends.end();
                }
                for (whose, facts) in new {
                    assert_eq!(told.insert(whose, facts), None, "{whose:?} twice");
                }
            });
            assert_eq!(times, 3);
            let (_, of) = told.iter().find(|((pid, _), _)| *pid == own).unwrap();
            let path = String::from_utf16(of.path.as_ref().unwrap()).unwrap();
            let program = std::env::current_exe().unwrap();
            let name = program.file_name().unwrap().to_str().unwrap();
            assert!(path.ends_with(name), "{path}");
            assert!(of.account.as_ref().unwrap().number().starts_with("S-1-"));
            assert_eq!(of.critical, Ok(false));
            assert!(of.integrity.unwrap() >= 0x1000);
        }
    }
}

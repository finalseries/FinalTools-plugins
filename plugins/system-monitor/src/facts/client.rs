//! The window's part. What was told is kept for all who ask about a process: it is of that one and stays so.

use std::collections::HashMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use super::wire::read;
use super::{Facts, Whose, PIPE};
use crate::ear::{open_service, Ear};
use crate::metrics::identity::Identity;

/// Afterwards only those that are still listed are kept. There are seldom a thousand.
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
                        let mut all = all();
                        if all.len() > MANY {
                            all.clear();
                        }
                        all.extend(new);
                    });
                }
            },
        );
        Listening { _ear: ear }
    }
}

fn hear(mut pipe: impl Read, ends: &AtomicBool, keep: &mut dyn FnMut(Vec<(Whose, Facts)>)) {
    while !ends.load(Ordering::Acquire) {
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
    use crate::ear::open;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    /// Both parts in one process, with no rights but those the test has: of itself it is told all.
    #[test]
    fn each_is_told_once() {
        let own = std::process::id();
        let pipe = format!(r"\\.\pipe\FinalTools.Facts.Test.{own}");
        let listeners = Arc::new(AtomicUsize::new(0));
        service::listen(&pipe, "D:P(A;;GA;;;WD)", listeners).unwrap();
        for _ in 0..2 {
            let pipe = open(&pipe, own).unwrap();
            let (ends, mut times) = (AtomicBool::new(false), 0);
            let mut told = HashMap::new();
            hear(pipe, &ends, &mut |new| {
                times += 1;
                ends.store(times == 3, Ordering::Release);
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

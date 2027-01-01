//! The service's part: each listener is told of all processes once, and then of those that are new.

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use super::wire::written;
use super::{Facts, Whose};
use crate::heat::service::End;
use crate::metrics::sys::list;

const EVERY: Duration = Duration::from_secs(1);

/// Who was told of already, as far as they are still there.
#[derive(Default)]
struct Told(HashSet<Whose>);

impl Told {
    fn new_ones(&mut self) -> Vec<(Whose, Facts)> {
        // The next time there will be a list again.
        let Ok((all, _)) = list::processes() else {
            return Vec::new();
        };
        let all = all.iter().filter(|p| p.created != 0);
        let all: HashSet<Whose> = all.map(|p| (p.pid, p.created)).collect();
        let new = all.difference(&self.0);
        let new = new.filter_map(|of| Some((*of, Facts::ask(*of)?)));
        let new = new.collect();
        self.0 = all;
        new
    }
}

/// `listeners` is how many there are, of whatever kind.
pub fn listen(pipe: &str, who: &str, listeners: Arc<AtomicUsize>) -> windows::core::Result<()> {
    for end in End::all(pipe, who)? {
        let listeners = listeners.clone();
        std::thread::spawn(move || loop {
            if end.waits() {
                listeners.fetch_add(1, Ordering::AcqRel);
                let mut told = Told::default();
                while end.says(&written(&told.new_ones())) {
                    std::thread::sleep(EVERY);
                }
                listeners.fetch_sub(1, Ordering::AcqRel);
            } else {
                std::thread::sleep(EVERY);
            }
            end.leaves();
        });
    }
    Ok(())
}

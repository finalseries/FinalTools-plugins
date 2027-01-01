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
    fn news(&mut self) -> Vec<u8> {
        // The next time there will be a list again.
        let Ok((all, _)) = list::processes() else {
            return written(&[]).0;
        };
        let all = all.iter().filter(|p| p.created != 0);
        let all: HashSet<Whose> = all.map(|p| (p.pid, p.created)).collect();
        self.say(all, Facts::ask, written)
    }

    /// What has no room is told the next time.
    fn say(
        &mut self,
        all: HashSet<Whose>,
        ask: impl Fn(Whose) -> Option<Facts>,
        written: impl Fn(&[(Whose, Facts)]) -> (Vec<u8>, usize),
    ) -> Vec<u8> {
        let new = all.difference(&self.0);
        let new: Vec<_> = new.filter_map(|of| Some((*of, ask(*of)?))).collect();
        let (out, count) = written(&new);
        self.0.retain(|of| all.contains(of));
        self.0.extend(new[..count].iter().map(|(of, _)| *of));
        out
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
                while end.says(&told.news()) {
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

#[cfg(test)]
mod tests {
    use super::super::wire::read;
    use super::*;
    use crate::source::Lack;

    #[test]
    fn what_had_no_room_is_told_the_next_time() {
        let mut told = Told::default();
        let all: HashSet<Whose> = (0..5).map(|n| (n, 1)).collect();
        let mut heard = Vec::new();
        for count in [2, 2, 1, 0] {
            let few = |new: &[(Whose, Facts)]| written(&new[..new.len().min(2)]);
            let ask = |_| Some(Facts::lacking(Lack::Denied));
            let out = told.say(all.clone(), ask, few);
            let new = read(&mut &out[..]).unwrap();
            assert_eq!(new.len(), count);
            heard.extend(new.into_iter().map(|(of, _)| of));
        }
        assert_eq!(heard.len(), 5);
        assert_eq!(heard.into_iter().collect::<HashSet<_>>(), all);
        // One that has ended is forgotten, and one that could not be asked any more was not told.
        let out = told.say(HashSet::from([(1, 1), (9, 1)]), |_| None, written);
        assert_eq!(read(&mut &out[..]).unwrap(), []);
        assert_eq!(told.0, HashSet::from([(1, 1)]));
    }
}

//! What each process has sent and received. Windows keeps that count to know what the network costs of the battery; it has
//! one number for both, and is not exact: see the table for C12 in SPEC-ADAPTATIONS.md. Nobody is told that it is more than
//! about so much.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use super::identity::Identity;
use super::rate::{per_second, Taken};
use super::sys::process::{NotOpen, Process, Rights};
use super::sys::taken;
use crate::source::{Lack, Shown};

/// Bytes a second of each process.
pub type Traffic = Arc<HashMap<Identity, Shown<f64>>>;

#[derive(Default)]
pub struct TrafficReader {
    before: HashMap<Identity, (u64, Taken)>,
}

/// What was counted for those that are still there, and when.
type Counts = Vec<(Identity, Result<(u64, Taken), Lack>)>;

impl TrafficReader {
    pub fn read(&mut self, processes: &[Identity], gap: Duration) -> Result<Traffic, Lack> {
        #[cfg(feature = "trial")]
        if let Some(made) = crate::trial::processes::traffic() {
            return Ok(Arc::new(made));
        }
        let read = super::read("traffic", "", || {
            let count = |id: &Identity| Some((*id, count(id).transpose()?));
            Ok(processes.iter().filter_map(count).collect::<Counts>())
        });
        let counts = read.inspect_err(|_| self.before.clear())?;
        Ok(Arc::new(self.take(counts, gap)))
    }

    fn take(&mut self, counts: Counts, gap: Duration) -> HashMap<Identity, Shown<f64>> {
        let before = std::mem::take(&mut self.before);
        let rate = |(id, now): (Identity, Result<(u64, Taken), Lack>)| {
            let (count, at) = match now {
                Ok(now) => now,
                Err(lack) => return (id, Shown::Unavailable(lack)),
            };
            self.before.insert(id, (count, at));
            let old = before.get(&id);
            let old = old.and_then(|(old, then)| Some((old, at.since(then, gap)?)));
            let rate = old.map_or(Shown::Reading, |(old, span)| per_second(*old, count, span));
            (id, rate)
        };
        counts.into_iter().map(rate).collect()
    }
}

/// None of one that is gone, or another by now.
fn count(id: &Identity) -> Result<Option<(u64, Taken)>, Lack> {
    let process = match Process::open(id.pid, Rights::Look) {
        Ok(process) => process,
        Err(NotOpen::Gone) => return Ok(None),
        Err(NotOpen::Lack(lack)) => return Err(lack),
    };
    if Some(process.created()?) != id.created {
        return Ok(None);
    }
    let (count, at) = taken(|| process.traffic());
    Ok(Some((count?, at)))
}

#[cfg(feature = "trial")]
impl super::Counters for Counts {
    fn counters(&mut self) -> Vec<&mut u64> {
        let each = self.iter_mut().filter_map(|(_, of)| of.as_mut().ok());
        each.map(|(count, _)| count).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::identity::Sequence;
    use super::super::rate::tests::{Clock, GAP};
    use super::*;

    fn id(pid: u32, created: u64) -> Identity {
        Identity {
            pid,
            created: Some(created),
            sequence: Sequence::Known(created),
        }
    }

    #[test]
    fn a_rate_is_of_one_process() {
        let (clock, mut reader) = (Clock::start(), TrafficReader::default());
        let (a, b) = (id(4, 1), id(4, 2));
        let first = reader.take(vec![(a, Ok((1000, clock.at(0))))], GAP);
        assert_eq!(first[&a], Shown::Reading);
        let then = reader.take(vec![(a, Ok((5000, clock.at(2000))))], GAP);
        assert_eq!(then[&a], Shown::Value(2000.));
        // Another with its number, and one that cannot be asked.
        let denied = (a, Err(Lack::Denied));
        let then = reader.take(vec![(b, Ok((9000, clock.at(3000)))), denied], GAP);
        assert_eq!(then[&b], Shown::Reading);
        assert_eq!(then[&a], Shown::Unavailable(Lack::Denied));
        // It counts from 0 again.
        let then = reader.take(vec![(b, Ok((1, clock.at(4000))))], GAP);
        assert_eq!(then[&b], Shown::Unavailable(Lack::Unreasonable));
    }

    #[test]
    fn what_this_process_moves_is_counted() {
        let own = Process::open(std::process::id(), Rights::Look);
        let Ok(own) = own else {
            panic!("this process");
        };
        let id = Identity {
            created: own.created().ok(),
            ..id(std::process::id(), 0)
        };
        let mut reader = TrafficReader::default();
        assert_eq!(reader.read(&[id], GAP).unwrap()[&id], Shown::Reading);
        std::thread::sleep(Duration::from_millis(50));
        // A test sends nothing anywhere.
        assert_eq!(reader.read(&[id], GAP).unwrap()[&id], Shown::Value(0.));
        let gone = Identity {
            created: Some(1),
            ..id
        };
        assert!(reader.read(&[gone], GAP).unwrap().is_empty());
    }
}

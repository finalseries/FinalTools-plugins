//! Has the four tables read at the interval of the settings, as long as somebody looks: one that hangs holds up no other
//! (SM-EDGE-801).

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{Confirmed, Kind, Link, Reader, Shared};
use crate::diagnostics::{note, Event};
use crate::source::{Lack, Shown, Source};

/// What comes within this time is shown together.
const GATHER: Duration = Duration::from_millis(300);

pub type Table = Vec<Arc<Link>>;

/// All there is at one moment.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub rows: Vec<Arc<Link>>,
    pub kinds: Vec<(Kind, Shown<()>)>,
    pub clock: i64,
}

pub struct Hub {
    kinds: Vec<(Kind, Source<Table>)>,
    asked: Option<Instant>,
    interval: Duration,
    /// Since when there is something that was not told yet.
    new: Option<Instant>,
}

impl Hub {
    /// `wake` is called whenever there may be something new for [`Hub::tick`], on any thread.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Hub {
        let wake = Arc::new(wake);
        let shared = Shared::default();
        let kinds = Kind::ALL.map(|kind| {
            let mut reader = Reader {
                kind,
                shared: shared.clone(),
                confirmed: Confirmed::new(),
            };
            let wake = wake.clone();
            let read = move |_| crate::metrics::read(kind.key(), "", || reader.read());
            (kind, Source::new(read, move || wake()))
        });
        Hub {
            kinds: kinds.into(),
            asked: None,
            interval: Duration::ZERO,
            new: None,
        }
    }

    /// Nobody has looked for a while. What was read then is not shown as if it was of now.
    pub fn begin_again(&mut self, now: Instant) {
        self.kinds.iter_mut().for_each(|(_, s)| s.begin_again(now));
        self.asked = None;
    }

    /// Takes in what has come, and asks anew when that is due. Whether anything else is to be shown now.
    pub fn tick(&mut self, interval: Duration, now: Instant) -> bool {
        let is_other = std::mem::replace(&mut self.interval, interval) != interval;
        for (n, (_, source)) in self.kinds.iter_mut().enumerate() {
            if is_other {
                source.every(interval, now);
            }
            if source.look(now) {
                self.new.get_or_insert(now);
                if matches!(source.shown(now), Shown::Unavailable(Lack::NoAnswer)) {
                    note(Event::SourceSilent(32 + n as u32));
                }
            }
        }
        if self.asked.is_none_or(|asked| now >= asked + interval) {
            self.asked = Some(now);
            self.kinds
                .iter_mut()
                .for_each(|(_, s)| s.ask(now, interval));
        }
        let is_all = !self.kinds.iter().any(|(_, s)| s.is_asked());
        let is_time = |new: &mut Instant| is_all || now >= *new + GATHER;
        self.new.take_if(is_time).is_some()
    }

    /// When [`Hub::tick`] has something to do although nothing wakes it.
    pub fn due(&self, now: Instant) -> Instant {
        let next = self.asked.map_or(now, |asked| asked + self.interval);
        let late = self.kinds.iter().filter_map(|(_, s)| s.changes_at());
        let new = self.new.map(|new| new + GATHER);
        late.chain(new).fold(next, Instant::min)
    }

    pub fn snapshot(&self, now: Instant) -> Snapshot {
        let mut rows = Vec::new();
        let mut kinds = Vec::new();
        let mut read: Option<Instant> = None;
        for (kind, source) in &self.kinds {
            let shown = source.shown(now);
            kinds.push((*kind, shown.map(|_| ())));
            if let Shown::Value(all) = shown {
                rows.extend(all.iter().cloned());
                let at = source.read_at();
                read = Some(read.map_or(at, |read| read.max(at)));
            }
        }
        let ago = read.map_or(0, |at| now.saturating_duration_since(at).as_millis() as i64);
        Snapshot {
            rows,
            kinds,
            clock: crate::time::now() - ago,
        }
    }
}

#[cfg(feature = "trial")]
impl crate::metrics::Counters for Table {
    fn counters(&mut self) -> Vec<&mut u64> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_this_process_opens_is_found_to_be_its_own() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut hub = Hub::new(|| ());
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let now = Instant::now();
            assert!(now < until);
            if hub.tick(Duration::from_secs(1), now) {
                let snapshot = hub.snapshot(now);
                let is_own = |l: &&Arc<Link>| l.key.local.port == port && l.listens();
                if let Some(own) = snapshot.rows.iter().find(is_own) {
                    assert_eq!(own.host.id().unwrap().pid, std::process::id());
                    assert!(snapshot.kinds.iter().any(|(_, s)| *s == Shown::Value(())));
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

//! Which process is meant. Its number alone says nothing: Windows gives it to another as soon as the process is gone. All
//! that acts on a process goes through [`Checker::check`] and the [`Held`] it gives (SM-REQ-301 to 306, SM-SAFE-05).

use std::sync::mpsc::{channel, sync_channel, Sender, SyncSender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::sys::list::{self, Sequences};
use super::sys::process::{NotOpen, Process, Rights};
use crate::source::Lack;

/// The number Windows gives each process and never again until it is started anew.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sequence {
    Known(u64),
    /// This Windows has them, and does not say it of this one.
    Unread,
    /// This Windows has none.
    Unsupported,
}

/// Good for one start of Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Identity {
    pub pid: u32,
    /// In 100 ns since 1601, whole: what is shown of it may be less. None when Windows does not say.
    pub created: Option<u64>,
    pub sequence: Sequence,
}

impl Identity {
    /// Whether two readings are of one process, for what is only shown or selected (SM-REQ-301).
    pub fn is(&self, other: &Identity) -> bool {
        self.created.is_some() && self == other
    }

    /// Whether they are certainly two, although not all is known of either.
    pub fn is_other(&self, other: &Identity) -> bool {
        let created = self.created.zip(other.created);
        let is_other = match (self.sequence, other.sequence) {
            (Sequence::Known(own), Sequence::Known(other)) => own != other,
            _ => false,
        };
        self.pid != other.pid || is_other || created.is_some_and(|(own, other)| own != other)
    }

    /// Whether anything can be known to be the same later. If not it can be neither selected nor acted on (SM-REQ-305).
    pub fn is_known(&self) -> bool {
        self.created.is_some()
    }

    /// Whether `parent`, which has the number of the one that started this, is that one and not one that got the number
    /// after it (SM-REQ-306).
    pub fn has_parent(&self, parent: &Identity) -> bool {
        let is_earlier = match (parent.sequence, self.sequence) {
            (Sequence::Known(parent), Sequence::Known(own)) => parent < own,
            (Sequence::Unsupported, Sequence::Unsupported) => true,
            _ => false,
        };
        let created = parent.created.zip(self.created);
        is_earlier && created.is_some_and(|(parent, own)| parent <= own)
    }

    /// Who started whom may decide what is acted on, and is not only shown (SM-REQ-306).
    pub fn may_decide(&self) -> bool {
        matches!(self.sequence, Sequence::Known(_))
    }
}

/// The very process that was meant. Windows gives its number to no other as long as this is there, so what is done
/// through it is done to that process or to none (SM-REQ-304).
pub struct Held {
    process: Process,
    identity: Identity,
}

impl Held {
    pub fn identity(&self) -> Identity {
        self.identity
    }

    pub(crate) fn process(&self) -> &Process {
        &self.process
    }

    /// What the process says it is now: the action of the tests. None when it has ended.
    pub fn read_back(&self) -> Option<Identity> {
        if self.process.has_ended() != Ok(false) {
            return None;
        }
        let sequence = match list::sequences() {
            Ok(Sequences::Of(of)) => Sequence::Known(*of.get(&self.identity.pid)?),
            Ok(Sequences::Unsupported) => Sequence::Unsupported,
            _ => Sequence::Unread,
        };
        Some(Identity {
            pid: self.identity.pid,
            created: self.process.created().ok(),
            sequence,
        })
    }
}

pub enum Verdict {
    Same(Held),
    /// It has ended, or the number is another's.
    Gone,
    /// It took too long, Windows refused, or too little is known. Nothing may be done.
    Unsure,
}

/// Why one is not held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotHeld {
    Gone,
    /// Windows refused it, or too little is known.
    Unsure(Lack),
}

/// One that is held and has the number and the time of the one that was meant. Only [`Loose::told`] makes it a [`Held`]:
/// with its sequence number, which Windows says of all at once.
pub struct Loose(Held);

/// Holds the process first and only then looks who it is: the other way round it could be another by the time it is held.
pub fn hold(of: &Identity) -> Result<Loose, NotHeld> {
    let unsure = |lack| NotHeld::Unsure(lack);
    // Without either of these nothing that is read now can show that it is the same.
    if of.sequence == Sequence::Unread {
        return Err(unsure(Lack::Unknown));
    }
    #[cfg(feature = "trial")]
    let of = &crate::trial::checks(*of);
    if of.created.is_none() {
        return Err(unsure(Lack::Unknown));
    }
    let process = match Process::open(of.pid, Rights::Look) {
        Ok(process) => process,
        Err(NotOpen::Gone) => return Err(NotHeld::Gone),
        Err(NotOpen::Lack(lack)) => return Err(unheld(of, lack)),
    };
    let has_ended = process.has_ended().map_err(unsure)?;
    // All of this is said of the one that is held, and not of whoever has the number.
    let (pid, created) = (
        process.id().map_err(unsure)?,
        process.created().map_err(unsure)?,
    );
    if has_ended || pid != of.pid || Some(created) != of.created {
        return Err(NotHeld::Gone);
    }
    Ok(Loose(Held {
        process,
        identity: *of,
    }))
}

impl Loose {
    /// `all` is to be read after this was held.
    pub fn told(self, all: &Result<Sequences, Lack>) -> Verdict {
        let Loose(held) = self;
        let of = held.identity;
        let is_same = match (of.sequence, all) {
            (Sequence::Known(own), Ok(Sequences::Of(all))) => all.get(&of.pid).map(|n| *n == own),
            (Sequence::Unsupported, Ok(Sequences::Unsupported)) => Some(true),
            _ => None,
        };
        // It may have ended while it was looked at, and then it is missing from the list.
        match (held.process.has_ended(), is_same) {
            (Ok(true), _) | (_, Some(false)) => Verdict::Gone,
            (Ok(false), Some(true)) => Verdict::Same(held),
            _ => Verdict::Unsure,
        }
    }

    /// Of one that nothing is to be done to yet.
    pub(crate) fn process(&self) -> &Process {
        &self.0.process
    }
}

fn check(of: &Identity) -> Verdict {
    match hold(of) {
        Ok(loose) => loose.told(&list::sequences()),
        Err(NotHeld::Gone) => Verdict::Gone,
        Err(NotHeld::Unsure(_)) => Verdict::Unsure,
    }
}

/// One that Windows does not let be held can be seen to be another, and never to be the same.
fn unheld(of: &Identity, lack: Lack) -> NotHeld {
    let Ok((all, _)) = list::processes() else {
        return NotHeld::Unsure(lack);
    };
    let Some(now) = all.iter().find(|p| p.pid == of.pid) else {
        return NotHeld::Gone;
    };
    match of.created {
        Some(created) if now.created != 0 && now.created != created => NotHeld::Gone,
        _ => NotHeld::Unsure(lack),
    }
}

type Question = (Identity, Instant, Sender<Verdict>);

/// Checks on a thread of its own, so that one that hangs holds nobody up.
pub struct Checker {
    asks: Mutex<SyncSender<Question>>,
}

/// So many may wait at once. With more than that one of them hangs, and the next would not be answered in time either.
const MOST: usize = 16;

/// How long anybody waits for it (SM-REQ-303).
pub const LIMIT: Duration = Duration::from_secs(2);

impl Default for Checker {
    fn default() -> Checker {
        Checker::with(check)
    }
}

impl Checker {
    fn with(check: impl Fn(&Identity) -> Verdict + Send + 'static) -> Checker {
        let (asks, asked) = sync_channel::<Question>(MOST);
        std::thread::spawn(move || {
            for (of, until, to) in asked {
                // Nobody waits for it any more.
                if Instant::now() < until {
                    let _ = to.send(check(&of));
                }
            }
        });
        Checker {
            asks: Mutex::new(asks),
        }
    }

    /// Not for the window's thread: it waits up to [`LIMIT`].
    pub fn check(&self, of: &Identity) -> Verdict {
        let until = Instant::now() + LIMIT;
        let (to, answer) = channel();
        let asks = self.asks.lock().map(|a| a.clone());
        let Ok(Ok(())) = asks.map(|a| a.try_send((*of, until, to))) else {
            return Verdict::Unsure;
        };
        // One that comes later is dropped, and with it what it holds.
        let left = until.saturating_duration_since(Instant::now());
        match answer.recv_timeout(left) {
            // It may have come in time and this thread not have had its turn.
            Ok(verdict) if Instant::now() < until => verdict,
            _ => Verdict::Unsure,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(created: Option<u64>, sequence: Sequence) -> Identity {
        Identity {
            pid: 7,
            created,
            sequence,
        }
    }

    use Sequence::*;

    #[test]
    fn two_readings_are_of_one_process_only_if_all_agrees() {
        let own = id(Some(5), Known(9));
        assert!(own.is(&own));
        assert!(!own.is(&Identity { pid: 8, ..own }));
        assert!(!own.is(&id(Some(6), Known(9))));
        assert!(!own.is(&id(Some(5), Known(10))));
        // Not to be read either time is no difference; the one time and not the other is.
        assert!(id(Some(5), Unread).is(&id(Some(5), Unread)));
        assert!(!own.is(&id(Some(5), Unread)));
        assert!(!id(Some(5), Unread).is(&own));
        assert!(id(Some(5), Unsupported).is(&id(Some(5), Unsupported)));
        let nameless = id(None, Known(9));
        assert!(!nameless.is(&nameless));
        // What cannot be read makes it neither the same nor another.
        for unsure in [nameless, id(Some(5), Unread), id(None, Unread)] {
            assert!(!own.is(&unsure) && !own.is_other(&unsure));
        }
        assert!(!own.is_other(&own));
        for other in [
            id(Some(6), Unread),
            id(None, Known(10)),
            id(Some(5), Known(10)),
        ] {
            assert!(own.is_other(&other));
        }
    }

    #[test]
    fn a_parent_was_there_first_by_the_clock_and_by_its_number() {
        let own = id(Some(5), Known(9));
        assert!(own.has_parent(&id(Some(4), Known(8))));
        assert!(own.has_parent(&id(Some(5), Known(8))));
        assert!(!own.has_parent(&id(Some(6), Known(8))));
        // Its number was given again after the clock went back.
        assert!(!own.has_parent(&id(Some(4), Known(10))));
        assert!(!own.has_parent(&id(Some(4), Unread)));
        assert!(!own.has_parent(&id(None, Known(8))));
        assert!(!id(None, Known(9)).has_parent(&id(Some(4), Known(8))));
        assert!(!id(Some(5), Unread).has_parent(&id(Some(4), Unread)));
        let old = id(Some(5), Unsupported);
        assert!(old.has_parent(&id(Some(4), Unsupported)));
        assert!(!old.may_decide());
        assert!(own.may_decide());
    }

    /// This process, as the lists have it.
    fn own() -> Identity {
        let own = crate::system::own_process();
        let sequence = match list::sequences().unwrap() {
            Sequences::Of(of) => Known(of[&own.id]),
            _ => Unsupported,
        };
        Identity {
            pid: own.id,
            created: Some(own.began),
            sequence,
        }
    }

    #[test]
    fn only_the_same_process_can_be_held() {
        let checker = Checker::default();
        let own = own();
        let Verdict::Same(held) = checker.check(&own) else {
            panic!("this process")
        };
        assert_eq!(held.identity(), own);
        assert_eq!(held.read_back(), Some(own));
        let created = own.created.map(|c| c - 1);
        let older = checker.check(&Identity { created, ..own });
        assert!(matches!(older, Verdict::Gone));
        let nobody = checker.check(&Identity { pid: 3, ..own });
        assert!(matches!(nobody, Verdict::Gone));
        let unknown = checker.check(&Identity {
            created: None,
            ..own
        });
        assert!(matches!(unknown, Verdict::Unsure));
        if let Known(n) = own.sequence {
            let other = Known(n + 1);
            let other = checker.check(&Identity {
                sequence: other,
                ..own
            });
            assert!(matches!(other, Verdict::Gone));
            let unread = checker.check(&Identity {
                sequence: Unread,
                ..own
            });
            assert!(matches!(unread, Verdict::Unsure));
        }
    }

    #[test]
    fn one_that_has_ended_is_gone_although_it_is_still_held() {
        let mut child = std::process::Command::new("cmd")
            .args(["/c", "pause"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let process = Process::open(child.id(), Rights::Look);
        let created = process.unwrap_or_else(|_| panic!()).created().unwrap();
        let sequence = match list::sequences().unwrap() {
            Sequences::Of(of) => Known(of[&child.id()]),
            _ => Unsupported,
        };
        let of = Identity {
            pid: child.id(),
            created: Some(created),
            sequence,
        };
        let checker = Checker::default();
        let Verdict::Same(held) = checker.check(&of) else {
            panic!("the child")
        };
        drop(child.stdin.take());
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(held.read_back(), None);
        assert!(matches!(checker.check(&of), Verdict::Gone));
    }

    #[test]
    fn more_checks_than_one_that_hangs_can_hold_are_unsure_at_once() {
        let (go, wait) = channel::<()>();
        let wait = Mutex::new(wait);
        let checker = Checker::with(move |_| {
            let _ = wait.lock().unwrap().recv();
            Verdict::Unsure
        });
        let of = id(Some(5), Known(9));
        let took: Vec<Duration> = std::thread::scope(|scope| {
            let ask = || {
                let began = Instant::now();
                assert!(matches!(checker.check(&of), Verdict::Unsure));
                began.elapsed()
            };
            let all: Vec<_> = (0..MOST + 4).map(|_| scope.spawn(ask)).collect();
            all.into_iter().map(|t| t.join().unwrap()).collect()
        });
        // One is being asked, and as many wait as may.
        assert!(took.iter().filter(|t| **t < LIMIT / 2).count() >= 3);
        assert!(took.iter().all(|t| *t < LIMIT + Duration::from_millis(500)));
        drop(go);
    }

    #[test]
    fn a_check_that_hangs_is_unsure_in_time_and_does_not_pile_up() {
        let (go, wait) = channel::<()>();
        let wait = Mutex::new(wait);
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = count.clone();
        let checker = Checker::with(move |_| {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = wait.lock().unwrap().recv();
            Verdict::Gone
        });
        let of = id(Some(1), Known(1));
        for _ in 0..2 {
            let began = Instant::now();
            assert!(matches!(checker.check(&of), Verdict::Unsure));
            let took = began.elapsed();
            assert!(took < LIMIT + Duration::from_millis(500), "{took:?}");
        }
        drop(go);
        // The second is not looked at any more, and the next is answered.
        assert!(matches!(checker.check(&of), Verdict::Gone));
        assert_eq!(count.load(std::sync::atomic::Ordering::SeqCst), 2);
    }
}

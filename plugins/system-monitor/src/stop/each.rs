//! Does one thing to each of many, on a few threads, and waits for none of them longer than it may: what another process
//! or a driver holds up holds up nothing else (SM-REQ-303, 520).

use std::collections::VecDeque;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::metrics::identity::LIMIT;

/// So many at once.
const THREADS: usize = 4;
/// So many may hang until the rest is given up.
const HANGING: usize = 16;

enum Told<R> {
    Began(usize, Instant),
    Done(usize, R, Instant),
}

type Queue<T> = Arc<Mutex<VecDeque<(usize, Arc<T>)>>>;

/// What came of each, in their order. None for one that took too long, or was not come to before `until`. What comes later
/// is dropped, and with it what it holds; a thread that hangs has only the one it hangs at.
pub fn each<T: Send + Sync + 'static, R: Send + 'static>(
    all: &[Arc<T>],
    until: Instant,
    does: impl Fn(&T) -> R + Send + Sync + 'static,
) -> Vec<Option<R>> {
    let queue: Queue<T> = Arc::new(Mutex::new(all.iter().cloned().enumerate().collect()));
    let (tell, told) = channel();
    let does = Arc::new(does);
    let work = || work(queue.clone(), does.clone(), tell.clone());
    (0..THREADS.min(all.len())).for_each(|_| work());
    let mut out: Vec<Option<R>> = all.iter().map(|_| None).collect();
    // When each that is at work has to be done, and how many are neither done nor given up.
    let mut at_work: Vec<(usize, Instant)> = Vec::new();
    let (mut left, mut hanging) = (all.len(), 0);
    // Whatever is told after that is too late, even if it is there to be heard.
    while left > 0 && Instant::now() < until {
        let first = at_work.iter().map(|(_, end)| *end).min();
        let next = first.unwrap_or(until).min(until);
        let wait = next.saturating_duration_since(Instant::now());
        match told.recv_timeout(wait) {
            Ok(Told::Began(n, at)) => at_work.push((n, at + LIMIT)),
            Ok(Told::Done(n, is, at_end)) => {
                // Not one that was given up.
                if let Some(at) = at_work.iter().position(|(of, _)| *of == n) {
                    // It counts when it was done, and not when that is heard.
                    let (_, end) = at_work.swap_remove(at);
                    out[n] = (at_end < end.min(until)).then_some(is);
                    left -= 1;
                }
            }
            Err(_) => {
                let now = Instant::now();
                let before = at_work.len();
                at_work.retain(|(_, end)| *end > now);
                let late = before - at_work.len();
                left -= late;
                hanging += late;
                if now >= until || hanging > HANGING {
                    break;
                }
                (0..late).for_each(|_| work());
            }
        }
    }
    queue.lock().unwrap_or_else(PoisonError::into_inner).clear();
    out
}

fn work<T: Send + Sync + 'static, R: Send + 'static>(
    queue: Queue<T>,
    does: Arc<impl Fn(&T) -> R + Send + Sync + 'static>,
    tell: Sender<Told<R>>,
) {
    std::thread::spawn(move || loop {
        let next = queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front();
        let Some((n, of)) = next else { return };
        if tell.send(Told::Began(n, Instant::now())).is_err() {
            return;
        }
        let is = does(&of);
        // Before it is told: whoever hears it may count on nothing being held here.
        drop(of);
        if tell.send(Told::Done(n, is, Instant::now())).is_err() {
            return;
        }
    });
}

/// How long all of it may take (SM-REQ-520).
pub const WHOLE: Duration = Duration::from_secs(10);

#[cfg(test)]
mod tests {
    use super::*;

    fn many(count: usize) -> Vec<Arc<usize>> {
        (0..count).map(Arc::new).collect()
    }

    #[test]
    fn each_is_done_once_and_in_its_place() {
        let until = Instant::now() + WHOLE;
        let done = each(&many(2000), until, |n| n * 2);
        assert!(done.iter().enumerate().all(|(n, is)| *is == Some(n * 2)));
        assert!(each(&many(0), until, |n| *n).is_empty());
    }

    #[test]
    fn those_that_hang_hold_up_none_of_the_others() {
        let began = Instant::now();
        let all = many(100);
        let done = each(&all, began + WHOLE, |n| {
            if n % 20 == 0 {
                std::thread::sleep(Duration::from_secs(30));
            }
        });
        // Well before any of them would have ended, and with room for a computer that is busy.
        assert!(began.elapsed() < Duration::from_secs(9));
        for (n, is) in done.iter().enumerate() {
            assert_eq!(is.is_none(), n % 20 == 0, "{n}");
        }
        // Only the ones that hang are still in use.
        let used = all.iter().filter(|a| Arc::strong_count(a) > 1).count();
        assert!(used <= 5, "{used}");
    }

    #[test]
    fn what_was_done_too_late_counts_for_nothing() {
        // All of it is there to be heard before anybody asks.
        assert!(each(&many(50), Instant::now(), |n| *n)
            .iter()
            .all(Option::is_none));
        let until = Instant::now() + Duration::from_secs(1);
        let done = each(&many(8000), until, |_| {
            std::thread::sleep(Duration::from_millis(1));
            Instant::now()
        });
        assert!(done.iter().any(Option::is_some) && done.iter().any(Option::is_none));
        assert!(done.iter().flatten().all(|at| *at < until));
    }

    #[test]
    fn it_ends_in_time_whatever_hangs() {
        let began = Instant::now();
        let hangs = |_: &usize| std::thread::sleep(Duration::from_secs(20));
        let done = each(&many(1000), began + Duration::from_millis(300), hangs);
        assert!(began.elapsed() < Duration::from_secs(1));
        assert!(done.iter().all(Option::is_none));
    }
}

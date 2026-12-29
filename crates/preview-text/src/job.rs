//! Something that is done beside the thread that draws.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SOON: Duration = Duration::from_millis(15);

/// It is told to stop when this is let go of.
pub struct Job<T> {
    stop: Arc<AtomicBool>,
    done: Receiver<T>,
    /// When to look for it next.
    pub due: Instant,
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl<T: Send + 'static> Job<T> {
    pub fn new(what: impl FnOnce(&AtomicBool) -> Option<T> + Send + 'static) -> Job<T> {
        let stop = Arc::new(AtomicBool::new(false));
        let (give, done) = channel();
        let stopped = stop.clone();
        std::thread::spawn(move || {
            if let Some(what) = what(&stopped) {
                let _ = give.send(what);
            }
        });
        Job {
            stop,
            done,
            due: Instant::now() + SOON,
        }
    }

    /// None as long as it is not done, and then what came of it, if anything did.
    pub fn get(&mut self, now: Instant) -> Option<Option<T>> {
        match self.done.try_recv() {
            Err(TryRecvError::Empty) => {
                self.due = now + SOON;
                None
            }
            Ok(what) => Some(Some(what)),
            Err(TryRecvError::Disconnected) => Some(None),
        }
    }
}

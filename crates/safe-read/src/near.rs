//! What was read of a file a moment ago, for a decoder that reads the same little pieces again and again. There is a limit
//! to it, and it is gone as soon as the file is let go of: nothing of it is there when somebody else has had the file.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// How long each piece is, but the last one.
pub(crate) const PIECE: u64 = 16 << 10;
/// How many are read at once by whoever reads one after another.
pub(crate) const AHEAD: u64 = 16;

/// What is kept of the file, for another thread than the one that reads it.
#[derive(Clone)]
pub struct Kept(pub(crate) Arc<Near>);

impl Kept {
    /// How much of what is wanted from there on is kept without a gap. If that is nothing, it has to be read.
    pub fn read(&self, at: u64, into: &mut [u8]) -> usize {
        let mut got = 0;
        while got < into.len() {
            let at = at + got as u64;
            let Ok(piece) = self.0.get(at / PIECE) else {
                break;
            };
            let from = piece.get((at % PIECE) as usize..).unwrap_or_default();
            let more = from.len().min(into.len() - got);
            if more == 0 {
                break;
            }
            into[got..got + more].copy_from_slice(&from[..more]);
            got += more;
        }
        got
    }
}

#[derive(Default)]
pub(crate) struct Near(Mutex<Pieces>);

#[derive(Default)]
struct Pieces {
    /// How many there may be.
    most: usize,
    /// The one that was used last is the last one.
    all: VecDeque<(u64, Arc<[u8]>)>,
    /// How often all of it was forgotten.
    times: u64,
}

impl Near {
    fn now(&self) -> MutexGuard<'_, Pieces> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Nothing is kept before this is said.
    pub fn keep(&self, bytes: usize) {
        let mut now = self.now();
        now.most = bytes / PIECE as usize;
        let over = now.all.len().saturating_sub(now.most);
        now.all.drain(..over);
    }

    pub fn is_on(&self) -> bool {
        self.now().most > 0
    }

    pub fn forget(&self) {
        let mut now = self.now();
        now.all.clear();
        now.times += 1;
    }

    /// The piece with this number, or else the time that is to be said with it once it is read.
    pub fn get(&self, number: u64) -> Result<Arc<[u8]>, u64> {
        let mut now = self.now();
        let at = now.all.iter().position(|(n, _)| *n == number);
        let Some(found) = at.and_then(|at| now.all.remove(at)) else {
            return Err(now.times);
        };
        now.all.push_back(found.clone());
        Ok(found.1)
    }

    pub fn has(&self, number: u64) -> bool {
        self.now().all.iter().any(|(n, _)| *n == number)
    }

    /// Not if all was forgotten since it was read.
    pub fn put(&self, number: u64, time: u64, piece: Arc<[u8]>) {
        let mut now = self.now();
        if now.times != time || now.most == 0 {
            return;
        }
        while now.all.len() >= now.most {
            now.all.pop_front();
        }
        now.all.push_back((number, piece));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_never_more_than_it_may_be_and_nothing_old_comes_back() {
        let near = Near::default();
        let piece = |n: u8| -> Arc<[u8]> { [n].into() };
        near.put(1, 0, piece(1));
        assert_eq!(near.get(1), Err(0), "nobody wants it kept");
        near.keep(3 * PIECE as usize);
        for n in 0..3 {
            near.put(n, 0, piece(n as u8));
        }
        assert!(near.get(0).is_ok());
        near.put(3, 0, piece(3));
        assert_eq!(near.get(1), Err(0), "it was not used for the longest");
        assert_eq!(near.get(0).as_deref(), Ok(&[0][..]));
        assert!(near.has(3) && !near.has(1));
        assert_eq!(near.now().all.len(), 3);
        near.keep(PIECE as usize);
        assert!(near.has(0) && near.now().all.len() == 1, "less is kept now");
        near.keep(0);
        assert!(!near.has(0));
        near.keep(3 * PIECE as usize);
        near.forget();
        assert_eq!(near.get(0), Err(1));
        // It was on its way when somebody wanted the file.
        near.put(0, 0, piece(9));
        assert_eq!(near.get(0), Err(1));
    }

    #[test]
    fn another_thread_reads_what_is_kept_up_to_the_first_gap() {
        let kept = Kept(Arc::default());
        kept.0.keep(4 * PIECE as usize);
        kept.0.put(2, 0, [2; PIECE as usize].into());
        kept.0.put(3, 0, [3; 5].into());
        let mut into = [0; 10];
        assert_eq!(kept.read(3 * PIECE - 2, &mut into), 7);
        assert_eq!(into, [2, 2, 3, 3, 3, 3, 3, 0, 0, 0]);
        assert_eq!(kept.read(3 * PIECE + 5, &mut into), 0);
        assert_eq!(kept.read(2 * PIECE - 1, &mut into), 0);
        kept.0.forget();
        assert_eq!(kept.read(2 * PIECE, &mut into), 0);
    }
}

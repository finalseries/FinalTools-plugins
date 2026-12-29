//! A file that is read as it is looked at: its process stays, and makes what is asked for, the most urgent first. What was
//! asked for and is not wanted any more is not begun. One thing that goes wrong is that thing's own: the process that was
//! at it is ended, another one goes on with the rest, and as long as the file is the one it was nothing else is lost.
//!
//! What is asked and what is answered is the format's own business. An [`Ask`] may be a password, so whatever has one here
//! writes over it when it is done with it.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};

use crate::reason::Reason;
use crate::win::wipe;

type Hear = Arc<dyn Fn() + Send + Sync>;

/// One thing that is asked for.
#[derive(Clone, PartialEq, Eq)]
pub struct Ask(Vec<u8>);

impl Ask {
    pub fn new(bytes: &[u8]) -> Ask {
        Ask(bytes.to_vec())
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl From<Vec<u8>> for Ask {
    fn from(bytes: Vec<u8>) -> Ask {
        Ask(bytes)
    }
}

impl Drop for Ask {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

impl std::fmt::Debug for Ask {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(to, "Ask({} bytes)", self.0.len())
    }
}

/// Why there is no answer. To ask for it again would come to the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    Late,
    /// It takes more memory than there may be.
    Memory,
    /// It broke the process that was at it.
    Broke,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// None for what comes without being asked for.
    pub ask: Option<Ask>,
    /// As those of [`crate::Content`].
    pub parts: Vec<Arc<[u8]>>,
    pub failed: Option<Failed>,
}

/// Tells that something else is wanted in that run.
pub(crate) type Tell = Arc<dyn Fn(u64) + Send + Sync>;

/// One and the same for all who have it.
#[derive(Clone)]
pub struct Book(Arc<Shelf>);

struct Shelf {
    run: u64,
    tell: Tell,
    state: Mutex<Now>,
}

#[derive(Default)]
struct Now {
    /// The number of the last one that was asked for.
    number: u64,
    wants: Vec<(u64, Ask)>,
    /// What a process has to be told first that takes the place of another.
    keys: Vec<Ask>,
    ready: VecDeque<Answer>,
    /// All that came and is still there somewhere.
    parts: Vec<Weak<[u8]>>,
    over: Option<Option<Reason>>,
    hear: Option<Hear>,
    /// See [`Book::may_grow`].
    grows: bool,
}

impl Book {
    pub(crate) fn new(run: u64, tell: Tell) -> Book {
        Book(Arc::new(Shelf {
            run,
            tell,
            state: Mutex::default(),
        }))
    }

    /// One without a process behind it: `tell` is told that [`Book::wanted`] is something else, and [`Book::put`] answers.
    pub fn by_hand(tell: impl Fn() + Send + Sync + 'static) -> Book {
        Book::new(0, Arc::new(move |_| tell()))
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// That is wanted now, the most urgent first, and nothing else any more.
    pub fn want(&self, mut all: Vec<Ask>) {
        let mut at = 0;
        while at < all.len() {
            let is_first = !all[..at].contains(&all[at]);
            if is_first {
                at += 1;
            } else {
                all.remove(at);
            }
        }
        {
            let mut now = self.now();
            if now.over.is_some() || now.wants.iter().map(|(_, a)| a).eq(&all) {
                return;
            }
            let before = std::mem::take(&mut now.wants);
            for ask in all {
                // One that is waited for already is still the same.
                let known = before.iter().find(|(_, b)| *b == ask).map(|(n, _)| *n);
                let number = known.unwrap_or_else(|| {
                    now.number += 1;
                    now.number
                });
                now.wants.push((number, ask));
            }
        }
        (self.0.tell)(self.0.run);
    }

    /// `hear` is told whenever something came, or nothing more does. It is not to take long.
    pub fn listen(&self, hear: impl Fn() + Send + Sync + 'static) {
        self.now().hear = Some(Arc::new(hear));
    }

    /// What is asked for may take more memory within a moment than there is in all. It is looked at much more often then, so
    /// that the process is ended before it took much more than it may.
    pub fn may_grow(&self) {
        self.now().grows = true;
    }

    pub(crate) fn grows(&self) -> bool {
        self.now().grows
    }

    fn tell(&self) {
        let hear = self.now().hear.clone();
        if let Some(hear) = hear {
            hear();
        }
    }

    /// What is wanted and did not come yet.
    pub fn wanted(&self) -> Vec<Ask> {
        self.now().wants.iter().map(|(_, a)| a.clone()).collect()
    }

    pub(crate) fn waits(&self) -> bool {
        !self.now().wants.is_empty()
    }

    /// The next one that came.
    pub fn next(&self) -> Option<Answer> {
        self.now().ready.pop_front()
    }

    /// Once nothing more comes, why that is. There is no reason to tell if its file is another one now.
    pub fn is_over(&self) -> Option<Option<Reason>> {
        let now = self.now();
        now.over.filter(|_| now.ready.is_empty())
    }

    /// The answer to that, if it is wanted still.
    pub fn put(&self, answer: Answer) {
        self.add(None, answer);
    }

    /// The answer to what was asked for with this number. When the same was asked for once more since, that is another one.
    /// Whether anybody waited for it.
    pub(crate) fn put_to(&self, number: u64, answer: Answer) -> bool {
        self.add(Some(number), answer)
    }

    fn add(&self, number: Option<u64>, answer: Answer) -> bool {
        let mut now = self.now();
        if now.over.is_some() {
            return false;
        }
        if number.is_some() || answer.ask.is_some() {
            let is_it = |(n, ask): &(u64, Ask)| match number {
                Some(number) => *n == number,
                None => Some(ask) == answer.ask.as_ref(),
            };
            let Some(at) = now.wants.iter().position(is_it) else {
                return false;
            };
            now.wants.remove(at);
        }
        now.parts.retain(|p| p.strong_count() > 0);
        now.parts.extend(answer.parts.iter().map(Arc::downgrade));
        now.ready.push_back(answer);
        drop(now);
        self.tell();
        true
    }

    pub(crate) fn asked(&self, number: u64) -> Option<Ask> {
        let now = self.now();
        let ask = now.wants.iter().find(|(n, _)| *n == number);
        ask.map(|(_, a)| a.clone())
    }

    /// The next process is to be asked this again, before anything else.
    pub(crate) fn keep(&self, ask: Ask) {
        let mut now = self.now();
        if now.over.is_none() && !now.keys.contains(&ask) {
            now.keys.push(ask);
        }
    }

    /// Nothing more comes. What was asked is not kept any longer.
    pub fn end(&self, why: Option<Reason>) {
        let mut now = self.now();
        let is_news = now.over.is_none();
        now.over.get_or_insert(why);
        now.wants.clear();
        now.keys.clear();
        drop(now);
        if is_news {
            self.tell();
        }
    }

    /// In bytes, whoever has them.
    pub(crate) fn bytes(&self) -> u64 {
        let mut now = self.now();
        // The memory of a part is there as long as something knows of it.
        now.parts.retain(|p| p.strong_count() > 0);
        let there = now.parts.iter().filter_map(Weak::upgrade);
        there.map(|p| p.len() as u64).sum()
    }

    /// All that the process is asked. A new one is asked first what nobody waits for.
    pub(crate) fn frame(&self, is_new: bool) -> Vec<u8> {
        let now = self.now();
        // Those have the numbers that are never given.
        let keys = now.keys.iter().filter(|_| is_new).map(|k| (0, k));
        let all: Vec<_> = keys.chain(now.wants.iter().map(|(n, a)| (*n, a))).collect();
        // Its length is known, so that nothing is left behind where it was shorter.
        let mut frame = Vec::with_capacity(all.iter().map(|(_, a)| a.0.len() + 12).sum());
        for (number, ask) in &all {
            frame.extend(number.to_le_bytes());
            frame.extend((ask.0.len() as u32).to_le_bytes());
            frame.extend(&ask.0);
        }
        frame
    }
}

/// What [`Book::frame`] made. What is no such thing ends it.
fn read(mut frame: &[u8]) -> Vec<(u64, Ask)> {
    let mut all = Vec::new();
    while let Some((number, rest)) = frame.split_first_chunk() {
        let Some((length, rest)) = rest.split_first_chunk() else {
            break;
        };
        let Some((ask, rest)) = rest.split_at_checked(u32::from_le_bytes(*length) as usize) else {
            break;
        };
        all.push((u64::from_le_bytes(*number), Ask::new(ask)));
        frame = rest;
    }
    all
}

impl PartialEq for Book {
    fn eq(&self, other: &Book) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Book {}

impl std::fmt::Debug for Book {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let now = self.now();
        let (ready, wants) = (now.ready.len(), now.wants.len());
        write!(to, "Book({ready} there, {wants} asked, {:?})", now.over)
    }
}

/// In the process that reads: what is to be made next.
#[derive(Default)]
pub(crate) struct Wants {
    state: Mutex<List>,
    more: Condvar,
}

#[derive(Default)]
struct List {
    next: VecDeque<(u64, Ask)>,
    /// Those that were taken last: whoever asks may not have heard of them yet.
    taken: VecDeque<u64>,
    /// Something was said since [`Wants::wait`] was over, even if it was that nothing is wanted.
    is_told: bool,
}

/// So many answers are never on their way.
const TAKEN: usize = 256;

impl Wants {
    fn state(&self) -> MutexGuard<'_, List> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// This is wanted in place of what was.
    pub fn set(&self, frame: &[u8]) {
        let mut state = self.state();
        let mut next: VecDeque<_> = read(frame).into();
        next.retain(|(n, _)| *n == 0 || !state.taken.contains(n));
        // What comes first for a new process is not taken back.
        let first: Vec<_> = state.next.drain(..).filter(|(n, _)| *n == 0).collect();
        first.into_iter().rev().for_each(|f| next.push_front(f));
        (state.next, state.is_told) = (next, true);
        self.more.notify_all();
    }

    pub fn take(&self) -> Option<(u64, Ask)> {
        let mut state = self.state();
        let (number, ask) = state.next.pop_front()?;
        if number != 0 {
            state.taken.push_back(number);
            if state.taken.len() > TAKEN {
                state.taken.pop_front();
            }
        }
        Some((number, ask))
    }

    /// Until something is said. That may be that nothing is wanted: whoever waits for this one is to hear that it has seen it.
    pub fn wait(&self) {
        let state = self.more.wait_while(self.state(), |s| !s.is_told);
        state.unwrap_or_else(PoisonError::into_inner).is_told = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn asks(all: &[&str]) -> Vec<Ask> {
        all.iter().map(|a| Ask::new(a.as_bytes())).collect()
    }

    fn answer(ask: &str, part: &[u8]) -> Answer {
        Answer {
            ask: Some(Ask::new(ask.as_bytes())),
            parts: vec![part.into()],
            failed: None,
        }
    }

    #[test]
    fn only_what_is_wanted_last_is_waited_for() {
        let told = Arc::new(AtomicU32::new(0));
        let to = told.clone();
        let book = Book::by_hand(move || {
            to.fetch_add(1, Ordering::Relaxed);
        });
        book.want(asks(&["a", "b", "a"]));
        assert_eq!(book.wanted(), asks(&["a", "b"]));
        book.want(asks(&["a", "b"]));
        assert_eq!(told.load(Ordering::Relaxed), 1, "it is the same");
        let first = book.now().wants[0].0;
        let second = book.now().wants[1].0;
        book.want(asks(&["b", "c"]));
        assert_eq!(book.now().wants[0].0, second);
        assert!(book.asked(first).is_none());
        book.put(answer("a", b"1"));
        assert!(book.next().is_none(), "nobody wants it any more");
        book.put(answer("b", b"22"));
        assert_eq!(book.wanted(), asks(&["c"]));
        assert_eq!(book.bytes(), 2);
        let got = book.next().unwrap();
        assert_eq!(book.bytes(), 2, "whoever has it");
        drop(got);
        assert_eq!(book.bytes(), 0);
        assert!(book.now().parts.is_empty(), "nor is its memory held");
        // It has another number when it is asked for once more.
        book.want(asks(&["b"]));
        let third = book.now().wants[0].0;
        assert_ne!(third, second);
        assert!(!book.put_to(second, answer("b", b"3")), "that was another");
        assert!(book.next().is_none() && book.put_to(third, answer("b", b"3")));
        book.end(Some(Reason::NotFound));
        book.end(None);
        assert_eq!(book.is_over(), None, "that one is there still");
        assert!(book.next().is_some());
        assert_eq!(book.is_over(), Some(Some(Reason::NotFound)));
        book.want(asks(&["d"]));
        assert!(book.wanted().is_empty());
    }

    #[test]
    fn the_other_side_makes_nothing_twice_and_keys_come_first() {
        let book = Book::by_hand(|| {});
        let wants = Wants::default();
        book.keep(Ask::new(b"key"));
        book.want(asks(&["a", "b"]));
        wants.set(&book.frame(true));
        // Another word before it began.
        book.want(asks(&["b", "a"]));
        wants.set(&book.frame(false));
        let next = || wants.take().map(|(_, a)| a.0.clone());
        assert_eq!(next(), Some(b"key".to_vec()));
        assert_eq!(next(), Some(b"b".to_vec()));
        // Its answer is on its way when this is asked.
        book.want(asks(&["b", "a", "c"]));
        wants.set(&book.frame(false));
        assert_eq!(next(), Some(b"a".to_vec()));
        assert_eq!(next(), Some(b"c".to_vec()));
        assert_eq!(next(), None);
        wants.wait();
        // Asked for and taken back before anybody looked: it is told all the same.
        wants.set(&[]);
        wants.wait();
        // What is no frame is not taken for one.
        wants.set(&[1, 0, 0, 0, 0, 0, 0, 0, 9, 0, 0, 0, 1]);
        assert_eq!(next(), None);
    }

    #[test]
    fn nobody_reads_a_password_in_what_is_written_of_it() {
        let ask = Ask::new(b"secret");
        assert_eq!(format!("{ask:?}"), "Ask(6 bytes)");
        let mut bytes = b"secret".to_vec();
        wipe(&mut bytes);
        assert_eq!(bytes, [0; 6]);
    }
}

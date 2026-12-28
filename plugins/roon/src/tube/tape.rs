//! A song or a film in memory that can be played while the rest of it still comes. Whoever reads it waits for what is not
//! here yet. It is fetched for as long as somebody holds it, and may be told to rest.

use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};
use std::time::Duration;

use super::native::forget_edits;
use crate::lock;

/// The first part: with it the player begins. It is some seconds of a song.
pub const HEAD: usize = 128 << 10;
/// Media Foundation reads in pieces of this size, and the last one before it begins: some files have a list of their parts
/// there. So that is fetched with the first.
const PIECE: usize = 256 << 10;
/// Parts after that. Of a larger one YouTube sends the rest slowly.
const PART: usize = 8 << 20;
/// What stops coming is asked for again after each of these.
const PAUSES: [Duration; 3] = [
    Duration::from_millis(300),
    Duration::from_secs(1),
    Duration::from_secs(3),
];

/// Gets the bytes from one up to another, and hands them over as they come for as long as they are wanted. The status, of
/// which only 206 has them.
pub type Get =
    Arc<dyn Fn((usize, usize), &mut dyn FnMut(&[u8]) -> bool) -> Option<u32> + Send + Sync>;

struct State {
    /// From the beginning as far as it is here.
    data: Vec<u8>,
    /// The end, until the rest is here up to it.
    tail: Vec<u8>,
    size: usize,
    /// Somebody fetches it just now.
    runs: bool,
    /// It is enough for now.
    rests: bool,
    broke: bool,
}

impl State {
    fn is_over(&self) -> bool {
        self.broke || self.data.len() >= self.size
    }

    /// Where the end that is here begins.
    fn end(&self) -> usize {
        self.size - self.tail.len()
    }

    /// What is there from one place up to another. None while that is not all here.
    fn part(&self, from: usize, to: usize) -> Option<&[u8]> {
        match from.checked_sub(self.end()) {
            Some(in_tail) if !self.tail.is_empty() => self.tail.get(in_tail..to - self.end()),
            _ => self.data.get(from..to),
        }
    }
}

pub struct Tape {
    state: Mutex<State>,
    news: Condvar,
    /// None for one that was here from the beginning.
    get: Option<Get>,
    /// Told once there comes no more of it.
    over: Box<dyn Fn() + Send + Sync>,
}

impl Tape {
    /// One that is here.
    pub fn whole(data: Vec<u8>) -> Arc<Tape> {
        let state = State {
            size: data.len(),
            data,
            tail: Vec::new(),
            runs: false,
            rests: false,
            broke: false,
        };
        Arc::new(Tape {
            state: Mutex::new(state),
            news: Condvar::new(),
            get: None,
            over: Box::new(|| ()),
        })
    }

    /// One of this size, once its first part and its last are here. None when that does not come. The rest is for [`Tape::run`], which
    /// whoever makes it calls, unless it rests.
    pub fn begin(
        size: usize,
        get: Get,
        rests: bool,
        over: Box<dyn Fn() + Send + Sync>,
    ) -> Option<Arc<Tape>> {
        // A small one is fetched as a whole.
        let end = match size > HEAD + PIECE {
            true => (size - 16) / PIECE * PIECE,
            false => size,
        };
        let head = HEAD.min(end);
        let fetch = |from: usize, to: usize, room: usize| {
            let mut data = Vec::with_capacity(room);
            let status = get((from, to), &mut |part| {
                data.extend_from_slice(part);
                data.len() < to - from
            });
            (status == Some(206) && data.len() == to - from).then_some(data)
        };
        let (data, tail) = std::thread::scope(|s| {
            let tail = (end < size).then(|| s.spawn(|| fetch(end, size, size - end)));
            let data = (size > 0).then(|| fetch(0, if end < size { head } else { size }, size));
            let tail = tail.map_or(Some(Vec::new()), |t| t.join().ok().flatten());
            (data.flatten(), tail)
        });
        let (mut data, tail) = (data?, tail?);
        // What the player is not to see is in there, and it did not begin yet.
        forget_edits(&mut data);
        let state = State {
            data,
            tail,
            size,
            runs: !rests,
            rests,
            broke: false,
        };
        Some(Arc::new(Tape {
            state: Mutex::new(state),
            news: Condvar::new(),
            get: Some(get),
            over,
        }))
    }

    pub fn size(&self) -> usize {
        lock(&self.state).size
    }

    /// There comes no more of it: it is all here, or it broke.
    pub fn is_over(&self) -> bool {
        lock(&self.state).is_over()
    }

    /// The rest of it could not be had.
    pub fn is_broken(&self) -> bool {
        lock(&self.state).broke
    }

    /// More of it is on its way.
    pub fn runs(&self) -> bool {
        lock(&self.state).runs
    }

    /// No more of it is fetched for now, or the rest of it is.
    pub fn rest(self: &Arc<Self>, on: bool) {
        let goes = {
            let mut state = lock(&self.state);
            state.rests = on;
            let goes = !on && !state.runs && !state.is_over();
            state.runs |= goes;
            goes
        };
        if goes {
            let own = Arc::downgrade(self);
            std::thread::spawn(move || Tape::run(&own));
        }
    }

    /// Fetches the rest, until it is to rest or nobody holds it any more.
    pub fn run(of: &Weak<Tape>) {
        let mut pauses = PAUSES.iter();
        loop {
            // Held only for a moment each time: it ends when the others let go of it.
            let Some((get, from, to)) = of.upgrade().and_then(|t| t.next()) else {
                return;
            };
            let mut came = false;
            let status = get((from, to), &mut |part| {
                came = true;
                of.upgrade().is_some_and(|t| t.add(part))
            });
            if came {
                pauses = PAUSES.iter();
            }
            let Some(tape) = of.upgrade() else { return };
            if lock(&tape.state).data.len() >= to {
                continue;
            }
            // The address is good for some hours only, and then it says no.
            let pause = pauses.next().filter(|_| status.is_none_or(|s| s == 206));
            let Some(pause) = pause else {
                lock(&tape.state).broke = true;
                continue;
            };
            drop(tape);
            if !came {
                std::thread::sleep(*pause);
            }
        }
    }

    /// What is to be fetched next. None when that is nothing, and then it does not run any more.
    fn next(&self) -> Option<(Get, usize, usize)> {
        let mut state = lock(&self.state);
        let get = self.get.clone().filter(|_| !state.is_over());
        if let Some(get) = get.filter(|_| !state.rests) {
            let from = state.data.len();
            return Some((get, from, (from + PART).min(state.end())));
        }
        state.runs = false;
        let over = state.is_over();
        drop(state);
        self.news.notify_all();
        if over {
            (self.over)();
        }
        None
    }

    /// Whether more is wanted.
    fn add(&self, part: &[u8]) -> bool {
        let mut state = lock(&self.state);
        let room = state.end() - state.data.len();
        state.data.extend_from_slice(&part[..part.len().min(room)]);
        let more = state.data.len() < state.end();
        if !more {
            let tail = std::mem::take(&mut state.tail);
            state.data.extend_from_slice(&tail);
        }
        self.news.notify_all();
        !state.rests && more
    }
}

/// Reads a tape, from one place on after the other.
pub struct Reader {
    tape: Arc<Tape>,
    at: Mutex<usize>,
    shut: Mutex<bool>,
}

impl Reader {
    pub fn new(tape: Arc<Tape>) -> Reader {
        Reader {
            tape,
            at: Mutex::default(),
            shut: Mutex::default(),
        }
    }

    pub fn size(&self) -> usize {
        self.tape.size()
    }

    pub fn at(&self) -> usize {
        *lock(&self.at)
    }

    pub fn go_to(&self, at: usize) {
        *lock(&self.at) = at;
    }

    /// As much as there is room for, or what is left of it, once that is here. None when it does not come.
    pub fn read(&self, to: &mut [u8]) -> Option<usize> {
        let mut at = lock(&self.at);
        let mut state = lock(&self.tape.state);
        let from = (*at).min(state.size);
        let end = from.saturating_add(to.len()).min(state.size);
        loop {
            if let Some(part) = state.part(from, end) {
                to[..part.len()].copy_from_slice(part);
                *at += part.len();
                return Some(part.len());
            }
            if state.broke || *lock(&self.shut) {
                return None;
            }
            let news = self.tape.news.wait(state);
            state = news.unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Whoever waits in [`Self::read`] is let go, and nobody waits there after this.
    pub fn shut(&self) {
        // With the state held nobody is between looking at it and waiting.
        let _state = lock(&self.tape.state);
        *lock(&self.shut) = true;
        self.tape.news.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    fn sound(size: usize) -> Vec<u8> {
        (0..size).map(|n| (n / 7) as u8).collect()
    }

    /// One that hands over what it is asked for in small parts, once `may` says so, and counts how often it is asked.
    fn slow(data: Vec<u8>, may: Arc<AtomicUsize>, asked: Arc<AtomicUsize>) -> Get {
        Arc::new(move |(from, to), on| {
            asked.fetch_add(1, Ordering::SeqCst);
            for part in data[from..to].chunks(10_000) {
                while may.load(Ordering::SeqCst) < from + 1 && from != PIECE * 3 {
                    std::thread::sleep(Duration::from_millis(1));
                }
                if !on(part) {
                    break;
                }
            }
            Some(206)
        })
    }

    fn until(is: impl Fn() -> bool) {
        let by = Instant::now() + Duration::from_secs(10);
        while !is() {
            assert!(Instant::now() < by);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn it_is_read_while_it_comes() {
        let data = sound(PIECE * 3 + 99);
        let (may, asked) = (Arc::new(AtomicUsize::new(1)), Arc::default());
        let get = slow(data.clone(), may.clone(), asked);
        let over = Arc::new(AtomicUsize::new(0));
        let own = over.clone();
        let over_now = Box::new(move || {
            own.fetch_add(1, Ordering::SeqCst);
        });
        let tape = Tape::begin(data.len(), get, true, over_now).unwrap();
        let reader = Reader::new(tape.clone());
        let mut to = vec![0; HEAD];
        assert_eq!(reader.read(&mut to), Some(HEAD));
        assert!(to == data[..HEAD] && !tape.is_over());
        // The end is here too, and nothing between.
        reader.go_to(PIECE * 3);
        assert_eq!(reader.read(&mut to), Some(99));
        assert!(to[..99] == data[PIECE * 3..]);
        reader.go_to(HEAD);
        // The rest comes only once it is wanted.
        may.store(usize::MAX, Ordering::SeqCst);
        tape.rest(false);
        let mut rest = vec![0; data.len()];
        assert_eq!(reader.read(&mut rest), Some(data.len() - HEAD));
        assert!(rest[..data.len() - HEAD] == data[HEAD..]);
        assert_eq!(reader.read(&mut rest), Some(0), "that was all");
        reader.go_to(PIECE * 9);
        assert_eq!(reader.read(&mut rest), Some(0));
        until(|| over.load(Ordering::SeqCst) == 1);
        assert!(tape.is_over() && !tape.is_broken());
    }

    #[test]
    fn nobody_waits_for_what_does_not_come() {
        let data = sound(PIECE * 3);
        let get: Get = Arc::new(move |(from, to), on| {
            let has = from != HEAD;
            let _ = has && on(&data[from..to]);
            Some(if has { 206 } else { 403 })
        });
        let tape = Tape::begin(PIECE * 3, get, true, Box::new(|| ())).unwrap();
        let reader = Arc::new(Reader::new(tape.clone()));
        reader.go_to(HEAD);
        // One that waits is let go.
        let own = reader.clone();
        let waits = std::thread::spawn(move || own.read(&mut [0; 9]));
        std::thread::sleep(Duration::from_millis(20));
        assert!(!waits.is_finished());
        reader.shut();
        assert_eq!(waits.join().unwrap(), None);
        // And another when it broke.
        let other = Reader::new(tape.clone());
        other.go_to(HEAD);
        tape.rest(false);
        assert_eq!(other.read(&mut [0; 9]), None);
        assert!(tape.is_over() && tape.is_broken());
    }

    #[test]
    fn it_goes_on_where_it_stopped() {
        let data = sound(PIECE * 3);
        let (own, asked) = (data.clone(), Arc::new(AtomicUsize::new(0)));
        let counts = asked.clone();
        let get: Get = Arc::new(move |(from, to), on| {
            // Each time the connection is gone after a while.
            counts.fetch_add(1, Ordering::SeqCst);
            on(&own[from..to.min(from + PIECE)]);
            (from != HEAD).then_some(206)
        });
        let tape = Tape::begin(data.len(), get, false, Box::new(|| ())).unwrap();
        Tape::run(&Arc::downgrade(&tape));
        assert!(tape.is_over() && !tape.is_broken());
        let mut all = vec![0; data.len()];
        assert_eq!(Reader::new(tape).read(&mut all), Some(data.len()));
        assert!(all == data && asked.load(Ordering::SeqCst) == 4);
    }

    #[test]
    fn what_nobody_holds_is_not_fetched() {
        let data = sound(PIECE * 3 + 99);
        let (may, asked) = (Arc::new(AtomicUsize::new(1)), Arc::default());
        let get = slow(data.clone(), may.clone(), Arc::clone(&asked));
        let tape = Tape::begin(data.len(), get, false, Box::new(|| panic!())).unwrap();
        let own = Arc::downgrade(&tape);
        let runs = std::thread::spawn(move || Tape::run(&own));
        until(|| asked.load(Ordering::SeqCst) == 3);
        drop(tape);
        may.store(usize::MAX, Ordering::SeqCst);
        runs.join().unwrap();
        assert_eq!(asked.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn one_without_a_beginning_is_none() {
        for status in [None, Some(200), Some(403)] {
            let get: Get = Arc::new(move |_, _| status);
            assert!(Tape::begin(HEAD, get, false, Box::new(|| ())).is_none());
        }
        let get: Get = Arc::new(|_, _| Some(206));
        assert!(Tape::begin(0, get, false, Box::new(|| ())).is_none());
    }
}

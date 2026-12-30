//! A song that is heard on a TV: it is read here ([`Decoder`]) and goes there piece by piece ([`crate::air`]). From outside it
//! is as one that Windows plays ([`super::media::Machine`]), and tells the same of itself.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};

use windows::Win32::Media::MediaFoundation::{
    MF_MEDIA_ENGINE_EVENT_ENDED, MF_MEDIA_ENGINE_EVENT_ERROR, MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA,
    MF_MEDIA_ENGINE_EVENT_SEEKED,
};

use super::media::{alone, Decoder, Hears};
use super::tape::{Reader, Tape};
use crate::air::{Far, Heard, AHEAD, PIECE, TURN};
use crate::lock;

enum Do {
    Pause(bool),
    Seek(f64),
    Loud(f64),
}

/// Where it is.
struct Place {
    /// What the TV has was begun here, in seconds, and its number there.
    from: f64,
    id: Option<u64>,
    /// How far that was heard, and how much there is of it.
    heard: Option<Heard>,
    given: u64,
    rate: u32,
    of: Option<f64>,
    plays: bool,
    /// It can be read.
    ready: bool,
}

impl Place {
    fn at(&self) -> f64 {
        let all = self.given as f64 / f64::from(self.rate.max(1));
        self.from + self.heard.map_or(0.0, |h| h.seconds(self.rate).min(all))
    }
}

pub struct Aired {
    does: Sender<Do>,
    place: Arc<Mutex<Place>>,
    far: Arc<Far>,
    reader: Arc<Reader>,
    /// It is not wanted any more, and tells nothing of itself after that.
    over: Arc<AtomicBool>,
}

impl Aired {
    /// It rests until it is told to go on.
    pub fn new(song: &Arc<Tape>, far: Arc<Far>, hears: Hears) -> Aired {
        let (does, wanted) = channel();
        let place = Arc::new(Mutex::new(Place {
            from: 0.0,
            id: None,
            heard: None,
            given: 0,
            rate: 0,
            of: None,
            plays: false,
            ready: false,
        }));
        let reader = Arc::new(Reader::new(song.clone()));
        let over = Arc::new(AtomicBool::new(false));
        let gone = over.clone();
        let hears: Hears = Box::new(move |event| {
            if !gone.load(Ordering::SeqCst) {
                hears(event);
            }
        });
        let (tape, own, to, from) = (song.clone(), place.clone(), far.clone(), reader.clone());
        std::thread::spawn(move || {
            alone(|media| {
                let decoder = media.and_then(|m| Decoder::new(m, &from).ok());
                let Some(decoder) = decoder else {
                    return hears(MF_MEDIA_ENGINE_EVENT_ERROR.0);
                };
                let mut work = Work {
                    decoder,
                    tape,
                    place: own,
                    far: to,
                    hears,
                    loud: 1.0,
                    whole: false,
                    sought: false,
                    rest: Vec::new(),
                };
                work.work(&wanted);
                let id = lock(&work.place).id;
                if let Some(id) = id {
                    work.far.over(id);
                }
            });
        });
        Aired {
            does,
            place,
            far,
            reader,
            over,
        }
    }

    pub fn pause(&self, on: bool) {
        // At once, also while the song is waited for.
        let mut place = lock(&self.place);
        place.plays = !on;
        if let Some(id) = place.id {
            self.far.hold(id, on);
        }
        drop(place);
        let _ = self.does.send(Do::Pause(on));
    }

    pub fn seek(&self, to: f64) {
        let _ = self.does.send(Do::Seek(to));
    }

    /// A part of how loud the TV is.
    pub fn loud(&self, part: f64) {
        let _ = self.does.send(Do::Loud(part));
    }

    /// As [`super::media::Machine::place`].
    pub fn place(&self) -> Option<(f64, Option<f64>, bool)> {
        let place = lock(&self.place);
        place.ready.then(|| (place.at(), place.of, place.plays))
    }
}

impl Drop for Aired {
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
        // The thread may wait for something of the tape, and would only then see that it is over.
        self.reader.shut();
        if let Some(id) = lock(&self.place).id {
            self.far.over(id);
        }
    }
}

struct Work {
    decoder: Decoder,
    tape: Arc<Tape>,
    place: Arc<Mutex<Place>>,
    far: Arc<Far>,
    hears: Hears,
    loud: f64,
    /// All of it was given to the TV.
    whole: bool,
    /// It was put somewhere, which is to be told once it is there.
    sought: bool,
    /// Was read, and is less than a piece.
    rest: Vec<[f32; 2]>,
}

impl Work {
    fn work(&mut self, wanted: &Receiver<Do>) {
        {
            let mut place = lock(&self.place);
            (place.of, place.ready) = (self.decoder.length(), true);
        }
        (self.hears)(MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA.0);
        loop {
            loop {
                match wanted.try_recv() {
                    Ok(does) => self.does(does),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
            match self.goes_on() {
                Ok(true) => continue,
                Ok(false) => {}
                Err(event) => {
                    (self.hears)(event);
                    return;
                }
            }
            match wanted.recv_timeout(TURN) {
                Ok(does) => self.does(does),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn does(&mut self, does: Do) {
        match does {
            Do::Pause(on) => {
                let id = lock(&self.place).id;
                if let Some(id) = id {
                    self.far.hold(id, on);
                }
            }
            Do::Seek(to) => {
                self.go_to(to);
                self.sought = true;
            }
            Do::Loud(part) => self.loud = part,
        }
    }

    /// What the TV has is not wanted any more, and it is begun anew here.
    fn go_to(&mut self, to: f64) {
        let mut place = lock(&self.place);
        (place.from, place.id) = (to.max(0.0), None);
        (place.heard, place.given) = (None, 0);
        self.rest.clear();
        self.whole = false;
    }

    /// Hands over a little more. True when there is more to be done at once; the event that it ended with, if it did.
    fn goes_on(&mut self) -> Result<bool, i32> {
        let wrong = MF_MEDIA_ENGINE_EVENT_ERROR.0;
        let id = lock(&self.place).id;
        let Some(id) = id else {
            return self.begin();
        };
        let Some(heard) = self.far.heard(id) else {
            // It goes on from there once the TV is back.
            let at = lock(&self.place).at();
            self.go_to(at);
            return Ok(false);
        };
        self.far.loud(id, self.loud as f32);
        let (given, rate) = {
            let mut place = lock(&self.place);
            place.heard = Some(heard);
            (place.given, place.rate)
        };
        if self.whole {
            return match heard.frames >= given {
                true => Err(MF_MEDIA_ENGINE_EVENT_ENDED.0),
                false => Ok(false),
            };
        }
        let waits = given.saturating_sub(heard.frames) + PIECE as u64;
        if waits > u64::from(rate) * AHEAD.as_millis() as u64 / 1000 {
            return Ok(false);
        }
        while self.rest.len() < PIECE && !self.whole {
            match self.decoder.next(&mut self.rest) {
                Ok(more) => self.whole = !more,
                Err(_) => return Err(wrong),
            }
        }
        // One of which the rest did not come seems to end.
        if self.whole && self.tape.is_broken() {
            return Err(wrong);
        }
        let count = match self.whole {
            true => self.rest.len(),
            false => PIECE,
        };
        // It may have been dropped while it was read, and then this is for nobody.
        self.far.give(id, rate, &self.rest[..count]);
        self.rest.drain(..count);
        lock(&self.place).given += count as u64;
        if self.whole {
            self.far.end(id);
        }
        Ok(true)
    }

    fn begin(&mut self) -> Result<bool, i32> {
        let wrong = MF_MEDIA_ENGINE_EVENT_ERROR.0;
        let from = lock(&self.place).from;
        let Some(id) = self.far.begin(Some(from)) else {
            return Ok(false);
        };
        if self.decoder.seek(from).is_err() {
            return Err(wrong);
        }
        // How it sounds is known for certain only with the first of it.
        self.rest.clear();
        while self.rest.is_empty() && !self.whole {
            match self.decoder.next(&mut self.rest) {
                Ok(more) => self.whole = !more,
                Err(_) => return Err(wrong),
            }
        }
        if self.whole && self.tape.is_broken() {
            return Err(wrong);
        }
        self.far.loud(id, self.loud as f32);
        {
            let mut place = lock(&self.place);
            self.far.hold(id, !place.plays);
            (place.id, place.rate) = (Some(id), self.decoder.rate());
            place.given = self.rest.len() as u64 * u64::from(self.whole);
        }
        if self.whole {
            self.far.give(id, self.decoder.rate(), &self.rest);
            self.far.end(id);
        }
        if std::mem::take(&mut self.sought) {
            (self.hears)(MF_MEDIA_ENGINE_EVENT_SEEKED.0);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    /// Two seconds of a song that was made for another plug-in's tests.
    const SONG: &[u8] = include_bytes!("../../../../crates/preview-media/samples/song.m4a");

    struct Test {
        far: Arc<Far>,
        own: Aired,
        events: Receiver<i32>,
        id: u64,
        /// Where in the song that begins, in milliseconds.
        from: Option<u64>,
        given: u64,
        rate: u32,
        held: Option<bool>,
        ends: u32,
    }

    impl Test {
        fn new(song: &[u8]) -> Test {
            let far = Arc::new(Far::default());
            far.place(true);
            far.comes();
            let (says, events) = channel();
            let hears = Box::new(move |event| says.send(event).unwrap_or(()));
            let own = Aired::new(&Tape::whole(song.to_vec()), far.clone(), hears);
            Test {
                far,
                own,
                events,
                id: 0,
                from: None,
                given: 0,
                rate: 0,
                held: None,
                ends: 0,
            }
        }

        fn event(&self) -> i32 {
            self.events.recv_timeout(Duration::from_secs(20)).unwrap()
        }

        fn take(&mut self) {
            for told in self.far.take() {
                match told["t"].as_str().unwrap() {
                    "drop" => {
                        (self.id, self.given) = (told["id"].as_u64().unwrap(), 0);
                        self.from = told["at"].as_u64();
                    }
                    "pcm" => {
                        let data = told["data"].as_str().unwrap();
                        let filled = data.trim_end_matches('=').len();
                        self.given += (filled * 3 / 4 / 4) as u64;
                        self.rate = told["rate"].as_u64().unwrap() as u32;
                    }
                    "hold" => self.held = told["on"].as_bool(),
                    "end" => self.ends += 1,
                    _ => {}
                }
            }
        }

        fn until(&mut self, what: &str, is: impl Fn(&Test) -> bool) {
            let by = Instant::now() + Duration::from_secs(20);
            while !is(self) {
                self.take();
                assert!(Instant::now() < by, "{what}");
                std::thread::sleep(Duration::from_millis(2));
            }
        }

        fn at(&self) -> f64 {
            self.own.place().unwrap().0
        }
    }

    #[test]
    fn a_song_is_read_ahead_of_the_tv_and_is_over_when_that_heard_it() {
        let mut t = Test::new(SONG);
        assert_eq!(t.event(), MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA.0);
        let of = t.own.place().unwrap().1.unwrap();
        t.until("it rests", |t| t.held == Some(true));
        t.own.pause(false);
        t.until("it goes on", |t| t.held == Some(false));
        let ahead = |t: &Test| u64::from(t.rate) * 2;
        t.until("there is enough", |t| {
            t.given > 0 && t.given + PIECE as u64 > ahead(t)
        });
        std::thread::sleep(TURN * 2);
        t.take();
        assert!(t.given <= ahead(&t) && t.at() == 0.0);
        assert_eq!(t.from, Some(0));
        // From the middle there is as much less of it.
        let middle = of / 2.0;
        let before = t.id;
        t.own.seek(middle);
        assert_eq!(t.event(), MF_MEDIA_ENGINE_EVENT_SEEKED.0);
        t.until("it is begun anew", |t| t.id != before && t.given > 0);
        assert!((t.at() - middle).abs() < 0.01);
        assert_eq!(t.from, Some((middle * 1000.0).round() as u64));
        while t.ends == 0 {
            let given = t.given;
            t.far.tells(t.id, given);
            t.until("there is more", |t| t.given > given || t.ends > 0);
        }
        let left = t.given as f64 / f64::from(t.rate);
        assert!((left - (of - middle)).abs() < 0.1, "{left} of {of}");
        t.far.tells(t.id, t.given);
        assert_eq!(t.event(), MF_MEDIA_ENGINE_EVENT_ENDED.0);
    }

    #[test]
    fn it_goes_on_from_what_was_heard_once_the_tv_is_back() {
        let mut t = Test::new(SONG);
        t.own.pause(false);
        t.until("it is there", |t| t.given > 40_000);
        let (id, second) = (t.id, u64::from(t.rate));
        t.far.tells(id, second);
        t.until("", |t| t.at() >= 1.0);
        t.far.goes();
        std::thread::sleep(TURN * 3);
        let at = t.at();
        assert!((1.0..1.6).contains(&at), "{at}");
        t.far.comes();
        t.until("it is there again", |t| t.id > id && t.given > 10_000);
        assert_eq!((t.at(), t.held), (at, Some(false)));
        // Nothing of it is heard any more, and it tells nothing.
        assert_eq!(t.event(), MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA.0);
        let last = t.id;
        let Test {
            far, own, events, ..
        } = t;
        drop(own);
        assert_eq!(far.take().last().unwrap()["t"], "drop");
        assert!(far.heard(last).is_none());
        assert!(events.recv_timeout(Duration::from_secs(5)).is_err());
    }

    #[test]
    fn what_is_no_song_is_said_to_be_wrong() {
        let t = Test::new(b"no song at all");
        assert_eq!(t.event(), MF_MEDIA_ENGINE_EVENT_ERROR.0);
    }
}
